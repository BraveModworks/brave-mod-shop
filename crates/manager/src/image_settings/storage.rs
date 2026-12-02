//! Immutable image objects under the manager-selected local store. Namespace
//! includes the exact bundle digest and field key; content digest alone never
//! grants access to another field's asset.
use super::{
    super::{
        digest, fail, read_bounded, regular_directory, regular_file, stage_file, sync_directory,
        valid_digest, PreviewManager, Result,
    },
    raster::MAX_IMAGE_BYTES,
};
use bms_sdk::form_settings::image_reference_digest;
use std::{collections::BTreeSet, fs, io, path::PathBuf};

const MAX_OBJECTS: usize = 64;
const MAX_STORE_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ImageObject {
    namespace: String,
    pub(super) digest: String,
    pub(crate) size: u64,
}

fn namespace(sha256: &str, key: &str) -> String {
    digest(format!("bms-preview-image-v1\0{sha256}\0{key}").as_bytes())
}

impl ImageObject {
    pub(super) fn new(sha256: &str, key: &str, bytes: &[u8]) -> Self {
        Self {
            namespace: namespace(sha256, key),
            digest: digest(bytes),
            size: bytes.len() as u64,
        }
    }

    fn filename(&self) -> String {
        format!("{}-{}.png", self.namespace, self.digest)
    }

    fn from_filename(name: &str, size: u64) -> Result<Self> {
        let (scope, hash) = name
            .strip_suffix(".png")
            .and_then(|name| name.split_once('-'))
            .filter(|(scope, hash)| valid_digest(scope) && valid_digest(hash))
            .ok_or_else(|| fail("invalid image object filename"))?;
        Ok(Self {
            namespace: scope.into(),
            digest: hash.into(),
            size,
        })
    }
}

fn pending_name(name: &str) -> bool {
    name.strip_prefix(".pending-")
        .and_then(|name| name.split_once('-'))
        .is_some_and(|(pid, seq)| {
            !pid.is_empty()
                && !seq.is_empty()
                && pid.bytes().all(|b| b.is_ascii_digit())
                && seq.bytes().all(|b| b.is_ascii_digit())
        })
}

struct ImageScan {
    objects: Vec<ImageObject>,
    pending: usize,
    bytes: u64,
}

impl PreviewManager {
    fn image_directory(&self, create: bool) -> Result<Option<PathBuf>> {
        let dir = self.root.join("images");
        match fs::symlink_metadata(&dir) {
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound && !create => return Ok(None),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                regular_directory(&self.root)?;
                fs::create_dir(&dir).map_err(|_| fail("cannot create preview image store"))?;
            }
            Err(_) => return Err(fail("cannot inspect preview image store")),
        }
        regular_directory(&dir)?;
        Ok(Some(dir))
    }

    fn scan_images(&self, verify: bool) -> Result<ImageScan> {
        let mut scan = ImageScan {
            objects: Vec::new(),
            pending: 0,
            bytes: 0,
        };
        let Some(dir) = self.image_directory(false)? else {
            return Ok(scan);
        };
        for (index, item) in fs::read_dir(&dir)
            .map_err(|_| fail("cannot inspect image store"))?
            .enumerate()
        {
            // A crash after publication but before dropping the staging name
            // may leave one extra hard link at the normal object limit.
            if index > MAX_OBJECTS {
                return Err(fail("preview image store exceeds object limit"));
            }
            let item = item.map_err(|_| fail("cannot inspect image object"))?;
            let size = regular_file(&item.path())?.len();
            if size > MAX_IMAGE_BYTES as u64 {
                return Err(fail("oversized image object"));
            }
            scan.bytes += size;
            if scan.bytes > MAX_STORE_BYTES + MAX_IMAGE_BYTES as u64 {
                return Err(fail("preview image store exceeds byte limit"));
            }
            let filename = item.file_name();
            let filename = filename
                .to_str()
                .ok_or_else(|| fail("invalid image object name"))?;
            if pending_name(filename) {
                scan.pending += 1;
                continue;
            }
            let object = ImageObject::from_filename(filename, size)?;
            if verify {
                self.verify_image_object(&object)?;
            }
            scan.objects.push(object);
        }
        if scan.pending == 0 && (scan.objects.len() > MAX_OBJECTS || scan.bytes > MAX_STORE_BYTES) {
            return Err(fail("preview image store exceeds bounds"));
        }
        scan.objects.sort_unstable();
        Ok(scan)
    }

    fn verify_image_object(&self, object: &ImageObject) -> Result<()> {
        let dir = self
            .image_directory(false)?
            .ok_or_else(|| fail("image store missing"))?;
        let bytes = read_bounded(&dir.join(object.filename()), MAX_IMAGE_BYTES)?;
        if bytes.len() as u64 != object.size
            || digest(&bytes) != object.digest
            || !bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        {
            return Err(fail("stored image content mismatch"));
        }
        Ok(())
    }

    pub(crate) fn verify_image_reference(&self, sha256: &str, key: &str, hash: &str) -> Result<()> {
        if !valid_digest(hash) {
            return Err(fail("invalid image digest"));
        }
        let dir = self
            .image_directory(false)?
            .ok_or_else(|| fail("image store missing"))?;
        let mut object = ImageObject {
            namespace: namespace(sha256, key),
            digest: hash.into(),
            size: 0,
        };
        object.size = regular_file(&dir.join(object.filename()))?.len();
        self.verify_image_object(&object)
    }

    pub(super) fn publish_image(&self, object: &ImageObject, bytes: &[u8]) -> Result<()> {
        let dir = self
            .image_directory(true)?
            .ok_or_else(|| fail("image store missing"))?;
        let target = dir.join(object.filename());
        match fs::symlink_metadata(&target) {
            Ok(_) => return self.verify_image_object(object),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return Err(fail("cannot inspect stored image")),
        }
        let scan = self.scan_images(false)?;
        if scan.objects.len() + scan.pending >= MAX_OBJECTS
            || scan.bytes + object.size > MAX_STORE_BYTES
        {
            return Err(fail("preview image store full; review cleanup"));
        }
        let pending = stage_file(&dir, bytes)?;
        match fs::hard_link(&pending.0, &target) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err(fail("cannot publish image object")),
        }
        self.verify_image_object(object)?;
        sync_directory(&dir)
    }

    pub(crate) fn plan_image_cleanup(&self) -> Result<(Vec<ImageObject>, usize)> {
        let scan = self.scan_images(true)?;
        let live: BTreeSet<_> = self
            .state
            .grouped_overrides
            .iter()
            .filter(|setting| setting.profile.is_none())
            .filter_map(|setting| {
                let hash = image_reference_digest(&setting.value)?;
                Some(format!(
                    "{}-{hash}.png",
                    namespace(&setting.sha256, &setting.key)
                ))
            })
            .collect();
        Ok((
            scan.objects
                .into_iter()
                .filter(|object| !live.contains(&object.filename()))
                .collect(),
            scan.pending,
        ))
    }

    pub(crate) fn remove_reviewed_image(&self, object: &ImageObject) -> Result<()> {
        self.verify_image_object(object)?;
        let dir = self
            .image_directory(false)?
            .ok_or_else(|| fail("image store missing"))?;
        fs::remove_file(dir.join(object.filename()))
            .map_err(|_| fail("cannot remove reviewed image"))
    }

    pub(crate) fn sync_image_store(&self) -> Result<()> {
        if let Some(dir) = self.image_directory(false)? {
            sync_directory(&dir)?;
        }
        Ok(())
    }
}
