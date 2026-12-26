//! Marketplace discovery, reviewed icon proxy, and verified package downloads.
//! Nothing returned here bypasses `bms_sdk` validation or user consent.
use crate::{
    lock_regular_owner,
    prompt::{self, Fact, Prompt, Tags, Tone},
    status, with, Res, Status, Store,
};
use reqwest::{redirect::Policy, Client, Url};
use serde::{de::DeserializeOwned, Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{hash_map::RandomState, HashMap, HashSet},
    hash::{BuildHasher, Hasher},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Mutex,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager, State};

mod icon_files;

const ORIGIN: &str = "https://bravemodworks.rrmtools.uk";
const PAGE_SIZE: u32 = 20;
const MAX_OFFSET: u32 = 10_000;
const MAX_JSON: usize = 2 * 1024 * 1024;
const MAX_ICON: usize = 256 * 1024;
const MAX_ICON_CACHE: usize = 64;
const MAX_BUNDLE: usize = 512 * 1024;

static PAGE_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static LISTING_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static STATUS_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static INSTALL_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static UUID_SEQ: AtomicU64 = AtomicU64::new(0);
static SHARED_CLIENT: Mutex<Option<Client>> = Mutex::new(None);
static ICON_CACHE: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum MarketplaceError {
    Busy,
    Unavailable,
    InvalidResponse,
    Unsupported,
    InvalidPage,
    InvalidListing,
    NotFound,
}

impl MarketplaceError {
    fn as_key(self) -> &'static str {
        match self {
            Self::Busy => "marketplace.busy",
            Self::Unsupported => "marketplace.unsupported",
            Self::NotFound => "marketplace.listingMissing",
            Self::Unavailable
            | Self::InvalidResponse
            | Self::InvalidPage
            | Self::InvalidListing => "marketplace.unavailable",
        }
    }
}

type Result<T> = std::result::Result<T, MarketplaceError>;

#[derive(Deserialize)]
struct Features {
    api_version: u8,
    catalogue: bool,
    #[serde(default)]
    downloads: bool,
    #[serde(default)]
    registry_publication: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MarketplaceStatus {
    distribution_advertised: bool,
    downloads_advertised: bool,
}

#[derive(Debug, Deserialize, Serialize)]
pub(crate) struct AuthorClaim {
    name: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) struct Listing {
    id: String,
    name: String,
    summary: String,
    description: String,
    category: String,
    authors: Vec<AuthorClaim>,
    repository_url: String,
    license: String,
    tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    icon_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    icon_alt: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MarketplacePage {
    listings: Vec<Listing>,
    next_offset: Option<u32>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub(crate) struct VerifiedBuild {
    brave: String,
    platform: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawVerifiedBuild {
    Full(VerifiedBuild),
    #[allow(dead_code)]
    Legacy(String),
}

fn deserialize_verified_builds<'de, D>(
    deserializer: D,
) -> std::result::Result<Vec<VerifiedBuild>, D::Error>
where
    D: Deserializer<'de>,
{
    let items: Option<Vec<RawVerifiedBuild>> = Option::deserialize(deserializer)?;
    Ok(items
        .unwrap_or_default()
        .into_iter()
        .filter_map(|item| match item {
            RawVerifiedBuild::Full(v) => Some(v),
            RawVerifiedBuild::Legacy(_) => None,
        })
        .collect())
}

#[derive(Debug, Deserialize, Serialize)]
struct ReleaseNote {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    channel: Option<String>,
    changelog: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    byte_length: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    capabilities: Vec<String>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "deserialize_verified_builds"
    )]
    verified_builds: Vec<VerifiedBuild>,
}

#[derive(Debug, Serialize)]
pub(crate) struct ListingDetails {
    listing: Listing,
    releases: Option<Vec<ReleaseNote>>,
}

#[derive(Deserialize)]
struct DownloadTicket {
    id: String,
}

struct RequestGuard(&'static AtomicBool);

impl RequestGuard {
    fn acquire(flag: &'static AtomicBool) -> Result<Self> {
        flag.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| Self(flag))
            .map_err(|_| MarketplaceError::Busy)
    }
}

impl Drop for RequestGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

fn client() -> Result<Client> {
    let mut cached = SHARED_CLIENT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = cached.as_ref() {
        return Ok(existing.clone());
    }
    let built = Client::builder()
        .https_only(true)
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|_| MarketplaceError::Unavailable)?;
    *cached = Some(built.clone());
    Ok(built)
}

fn endpoint(path: &str) -> Url {
    Url::parse(&format!("{ORIGIN}{path}")).expect("fixed marketplace endpoint")
}

fn page_url(offset: u32) -> Result<Url> {
    if offset > MAX_OFFSET || !offset.is_multiple_of(PAGE_SIZE) {
        return Err(MarketplaceError::InvalidPage);
    }
    let mut url = endpoint("/v1/mods");
    url.query_pairs_mut()
        .append_pair("sort", "updated")
        .append_pair("limit", &PAGE_SIZE.to_string())
        .append_pair("offset", &offset.to_string());
    Ok(url)
}

pub(crate) fn valid_id(id: &str) -> bool {
    let id = id.as_bytes();
    (1..=128).contains(&id.len())
        && id[0].is_ascii_alphanumeric()
        && id
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(b))
}

fn valid_hex64(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn valid_uuid(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => *b == b'-',
            _ => b.is_ascii_digit() || (b'a'..=b'f').contains(b) || (b'A'..=b'F').contains(b),
        })
}

fn parse_icon_path(path: &str) -> Option<(&str, &str)> {
    let rest = path.strip_prefix("/media/")?;
    let (digest, ext) = rest.split_once('.')?;
    (valid_hex64(digest) && matches!(ext, "png" | "jpg" | "webp")).then_some((digest, ext))
}

fn valid_image_magic(bytes: &[u8], ext: &str) -> bool {
    match ext {
        "png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "jpg" => bytes.starts_with(b"\xff\xd8\xff"),
        "webp" => bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP",
        _ => false,
    }
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn random_uuid_v4() -> String {
    let sample = |salt: u64| {
        let mut h = RandomState::new().build_hasher();
        h.write_u64(salt);
        h.write_u128(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos()),
        );
        h.write_u64(UUID_SEQ.fetch_add(1, Ordering::Relaxed));
        h.finish()
    };
    let mut hi = sample(0x9e37_79b9_7f4a_7c15);
    let mut lo = sample(0xc2b2_ae3d_27d4_eb4f);
    hi = (hi & 0xffff_ffff_ffff_0fff) | 0x0000_0000_0000_4000;
    lo = (lo & 0x3fff_ffff_ffff_ffff) | 0x8000_0000_0000_0000;
    format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        (hi >> 32) as u32,
        ((hi >> 16) & 0xffff) as u16,
        (hi & 0xffff) as u16,
        (lo >> 48) as u16,
        lo & 0x0000_ffff_ffff_ffff
    )
}

fn listing_url(id: &str) -> Result<Url> {
    if !valid_id(id) {
        return Err(MarketplaceError::InvalidListing);
    }
    Ok(endpoint(&format!("/v1/mods/{id}")))
}

fn append_bounded_limit(body: &mut Vec<u8>, chunk: &[u8], limit: usize) -> Result<()> {
    if chunk.len() > limit.saturating_sub(body.len()) {
        return Err(MarketplaceError::InvalidResponse);
    }
    body.extend_from_slice(chunk);
    Ok(())
}

#[cfg(test)]
fn append_bounded(body: &mut Vec<u8>, chunk: &[u8]) -> Result<()> {
    append_bounded_limit(body, chunk, MAX_JSON)
}

async fn read_body_limit(mut response: reqwest::Response, limit: usize) -> Result<Vec<u8>> {
    if response.content_length().is_some_and(|n| n > limit as u64) {
        return Err(MarketplaceError::InvalidResponse);
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| MarketplaceError::Unavailable)?
    {
        append_bounded_limit(&mut body, &chunk, limit)?;
    }
    Ok(body)
}

async fn read_json<T: DeserializeOwned>(client: &Client, url: Url) -> Result<T> {
    let response = client
        .get(url)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await
        .map_err(|_| MarketplaceError::Unavailable)?;
    match response.status() {
        reqwest::StatusCode::OK => (),
        reqwest::StatusCode::NOT_FOUND => return Err(MarketplaceError::NotFound),
        _ => return Err(MarketplaceError::Unavailable),
    }
    let json = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("application/json"));
    if !json {
        return Err(MarketplaceError::InvalidResponse);
    }
    let body = read_body_limit(response, MAX_JSON).await?;
    serde_json::from_slice(&body).map_err(|_| MarketplaceError::InvalidResponse)
}

fn check_features(features: Features) -> Result<MarketplaceStatus> {
    if features.api_version != 1 || !features.catalogue {
        return Err(MarketplaceError::Unsupported);
    }
    Ok(MarketplaceStatus {
        distribution_advertised: features.downloads && features.registry_publication,
        downloads_advertised: features.downloads,
    })
}

async fn capabilities(client: &Client) -> Result<MarketplaceStatus> {
    let features = read_json(client, endpoint("/v1/capabilities"))
        .await
        .map_err(|error| match error {
            MarketplaceError::NotFound => MarketplaceError::Unavailable,
            other => other,
        })?;
    check_features(features)
}

pub(crate) fn plain_text(value: &str, min: usize, max: usize, multiline: bool) -> bool {
    let len = value.chars().count();
    (min..=max).contains(&len)
        && (min == 0 || !value.trim().is_empty())
        && !value
            .chars()
            .any(|c| c.is_control() && !(multiline && matches!(c, '\n' | '\r' | '\t')))
}

fn valid_repository(value: &str) -> bool {
    value.len() <= 2048
        && Url::parse(value).is_ok_and(|url| {
            url.scheme() == "https"
                && url.host_str() == Some("github.com")
                && url.username().is_empty()
                && url.password().is_none()
                && url.port().is_none()
                && url.query().is_none()
                && url.fragment().is_none()
        })
}

impl Listing {
    fn valid(&self) -> bool {
        valid_id(&self.id)
            && plain_text(&self.name, 1, 128, false)
            && plain_text(&self.summary, 1, 500, true)
            && plain_text(&self.description, 0, 16_000, true)
            && plain_text(&self.category, 1, 64, false)
            && plain_text(&self.license, 1, 128, false)
            && valid_repository(&self.repository_url)
            && self.authors.len() <= 16
            && self
                .authors
                .iter()
                .all(|a| plain_text(&a.name, 1, 128, false))
            && self.tags.len() <= 32
            && self.tags.iter().all(|tag| plain_text(tag, 1, 64, false))
            && self
                .icon_path
                .as_deref()
                .is_none_or(|path| parse_icon_path(path).is_some())
            && self
                .icon_alt
                .as_deref()
                .is_none_or(|alt| plain_text(alt, 0, 300, false))
    }
}

fn project_listing(id: &str, listing: Listing) -> Result<Listing> {
    if listing.id != id || !listing.valid() {
        return Err(MarketplaceError::InvalidResponse);
    }
    Ok(listing)
}

fn project_releases(releases: Vec<ReleaseNote>) -> Result<Vec<ReleaseNote>> {
    if releases.len() > 100
        || !releases.iter().all(|release| {
            plain_text(&release.version, 1, 128, false)
                && release.id.as_deref().is_none_or(valid_uuid)
                && release
                    .channel
                    .as_deref()
                    .is_none_or(|c| matches!(c, "stable" | "beta" | "alpha"))
                && release.sha256.as_deref().is_none_or(valid_hex64)
                && release
                    .capabilities
                    .iter()
                    .all(|cap| plain_text(cap, 1, 64, false))
                && release.verified_builds.iter().all(|b| {
                    plain_text(&b.brave, 1, 40, false) && plain_text(&b.platform, 1, 32, false)
                })
                && release
                    .changelog
                    .as_deref()
                    .is_none_or(|text| plain_text(text, 0, 16_000, true))
        })
    {
        return Err(MarketplaceError::InvalidResponse);
    }
    Ok(releases)
}

fn project_page(offset: u32, listings: Vec<Listing>) -> Result<MarketplacePage> {
    let mut ids = HashSet::new();
    if listings.len() > PAGE_SIZE as usize
        || !listings
            .iter()
            .all(|listing| listing.valid() && ids.insert(&listing.id))
    {
        return Err(MarketplaceError::InvalidResponse);
    }
    let next = offset + PAGE_SIZE;
    let next_offset = (listings.len() == PAGE_SIZE as usize && next <= MAX_OFFSET).then_some(next);
    Ok(MarketplacePage {
        listings,
        next_offset,
    })
}

fn install_prompt(
    name: &str,
    id: &str,
    version: &str,
    sha256: &str,
    capabilities: &[String],
    update: bool,
) -> Prompt {
    Prompt {
        tone: Tone::Warning,
        title: if update {
            "marketplace.updatePromptTitle"
        } else {
            "marketplace.installPromptTitle"
        },
        body: if update {
            "marketplace.updatePromptBody"
        } else {
            "marketplace.installPromptBody"
        },
        confirm: if update {
            "common.update"
        } else {
            "common.install"
        },
        facts: vec![
            Fact {
                label: "common.package",
                value: format!("{name} ({id})"),
            },
            Fact {
                label: "common.version",
                value: version.to_owned(),
            },
            Fact {
                label: "prompt.sha256",
                value: sha256.to_owned(),
            },
        ],
        tags: Some(Tags {
            label: "preview.capabilities",
            items: capabilities.to_vec(),
        }),
    }
}

#[tauri::command]
pub(crate) async fn marketplace_page(offset: u32) -> Result<MarketplacePage> {
    let url = page_url(offset)?;
    let _guard = RequestGuard::acquire(&PAGE_IN_FLIGHT)?;
    let client = client()?;
    capabilities(&client).await?;
    project_page(offset, read_json(&client, url).await?)
}

#[tauri::command]
pub(crate) async fn marketplace_listing(id: String) -> Result<ListingDetails> {
    let url = listing_url(&id)?;
    let _guard = RequestGuard::acquire(&LISTING_IN_FLIGHT)?;
    let client = client()?;
    capabilities(&client).await?;
    let listing = project_listing(&id, read_json(&client, url).await?)?;
    let releases = read_json(&client, endpoint(&format!("/v1/mods/{id}/versions")))
        .await
        .and_then(project_releases)
        .ok();
    Ok(ListingDetails { listing, releases })
}

#[tauri::command]
pub(crate) async fn marketplace_status() -> Result<MarketplaceStatus> {
    let _guard = RequestGuard::acquire(&STATUS_IN_FLIGHT)?;
    capabilities(&client()?).await
}

async fn download_icon(path: &str) -> Result<Vec<u8>> {
    let response = client()?
        .get(endpoint(path))
        .send()
        .await
        .map_err(|_| MarketplaceError::Unavailable)?;
    match response.status() {
        reqwest::StatusCode::OK => (),
        reqwest::StatusCode::NOT_FOUND => return Err(MarketplaceError::NotFound),
        _ => return Err(MarketplaceError::Unavailable),
    }
    let bytes = read_body_limit(response, MAX_ICON).await?;
    if !icon_files::matches(path, &bytes) {
        return Err(MarketplaceError::InvalidResponse);
    }
    Ok(bytes)
}

#[tauri::command]
pub(crate) async fn marketplace_icon(app: AppHandle, path: String) -> Result<String> {
    let (_, ext) = parse_icon_path(&path).ok_or(MarketplaceError::InvalidResponse)?;
    {
        let cached = ICON_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(uri) = cached.as_ref().and_then(|map| map.get(&path)) {
            return Ok(uri.clone());
        }
    }
    let folder = app.path().app_cache_dir().map(|d| d.join("listing-icons"));
    let saved = folder
        .as_ref()
        .ok()
        .and_then(|d| icon_files::read(d, &path));
    let bytes = match saved {
        Some(bytes) => bytes,
        None => {
            let bytes = download_icon(&path).await?;
            if let Ok(folder) = &folder {
                icon_files::write(folder, &path, &bytes);
            }
            bytes
        }
    };
    let mime = match ext {
        "png" => "image/png",
        "jpg" => "image/jpeg",
        "webp" => "image/webp",
        _ => return Err(MarketplaceError::InvalidResponse),
    };
    let uri = format!("data:{mime};base64,{}", encode_base64(&bytes));
    let mut cached = ICON_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let map = cached.get_or_insert_with(HashMap::new);
    if map.len() < MAX_ICON_CACHE {
        map.insert(path, uri.clone());
    }
    Ok(uri)
}

fn ensure_install_allowed(s: &State<'_, Store>) -> Res<()> {
    let _owner = lock_regular_owner(s)?;
    s.regular
        .lock()
        .map_err(|_| "native.recovery")?
        .allow_mutation()
}

#[tauri::command]
pub(crate) async fn marketplace_install(
    app: AppHandle,
    s: State<'_, Store>,
    id: String,
    version_id: String,
) -> Res<Option<Status>> {
    let url = listing_url(&id).map_err(|e| e.as_key())?;
    if !valid_uuid(&version_id) {
        return Err("marketplace.unavailable".into());
    }
    let _guard = RequestGuard::acquire(&INSTALL_IN_FLIGHT).map_err(|e| e.as_key())?;
    ensure_install_allowed(&s)?;

    let client = client().map_err(|e| e.as_key())?;
    let status_flags = capabilities(&client).await.map_err(|e| e.as_key())?;
    if !status_flags.downloads_advertised {
        return Err("marketplace.unavailable".into());
    }
    let listing = project_listing(&id, read_json(&client, url).await.map_err(|e| e.as_key())?)
        .map_err(|e| e.as_key())?;
    let releases =
        read_json::<Vec<ReleaseNote>>(&client, endpoint(&format!("/v1/mods/{id}/versions")))
            .await
            .and_then(project_releases)
            .map_err(|e| e.as_key())?;
    let target = releases
        .into_iter()
        .find(|r| r.id.as_deref() == Some(version_id.as_str()))
        .ok_or("marketplace.listingMissing")?;
    let expected_sha = target
        .sha256
        .filter(|s| valid_hex64(s))
        .ok_or("marketplace.unavailable")?;
    let expected_size = target
        .byte_length
        .filter(|n| *n > 0 && *n <= MAX_BUNDLE as u64)
        .ok_or("marketplace.unavailable")?;

    let request_body = serde_json::to_vec(&serde_json::json!({
        "request_id": random_uuid_v4(),
        "source": "desktop"
    }))
    .map_err(|_| "marketplace.unavailable")?;
    let ticket_resp = client
        .post(endpoint(&format!("/v1/versions/{version_id}/download")))
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .header(reqwest::header::ACCEPT, "application/json")
        .body(request_body)
        .send()
        .await
        .map_err(|_| "marketplace.unavailable")?;
    if ticket_resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Err("marketplace.listingMissing".into());
    }
    if ticket_resp.status() != reqwest::StatusCode::OK {
        return Err("marketplace.unavailable".into());
    }
    let ticket_bytes = read_body_limit(ticket_resp, MAX_JSON)
        .await
        .map_err(|e| e.as_key())?;
    let ticket: DownloadTicket =
        serde_json::from_slice(&ticket_bytes).map_err(|_| "marketplace.unavailable")?;
    if !valid_uuid(&ticket.id) {
        return Err("marketplace.unavailable".into());
    }

    let download_resp = client
        .get(endpoint(&format!("/v1/downloads/{}", ticket.id)))
        .send()
        .await
        .map_err(|_| "marketplace.unavailable")?;
    if download_resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Err("marketplace.listingMissing".into());
    }
    if download_resp.status() != reqwest::StatusCode::OK {
        return Err("marketplace.unavailable".into());
    }
    let bytes = read_body_limit(download_resp, MAX_BUNDLE)
        .await
        .map_err(|_| "marketplace.unavailable")?;
    let actual_sha = format!("{:x}", Sha256::digest(&bytes));
    if bytes.len() as u64 != expected_size || actual_sha != expected_sha {
        return Err("marketplace.unavailable".into());
    }

    let package = bms_sdk::verify_package(&bytes).map_err(|e| e.to_string())?;
    if package.id() != listing.id || package.version().to_string() != target.version {
        return Err("marketplace.unavailable".into());
    }

    let already_installed = {
        let guard = lock_regular_owner(&s)?;
        guard
            .as_ref()
            .is_ok_and(|m| m.entries().iter().any(|entry| entry.id == id))
    };
    let consent_prompt = install_prompt(
        &listing.name,
        package.id(),
        &package.version().to_string(),
        &actual_sha,
        package.capabilities(),
        already_installed,
    );
    if !prompt::confirm(&app, &consent_prompt)
        .await
        .map_err(|_| "marketplace.unavailable")?
    {
        return Ok(None);
    }

    with(&s, |m| {
        m.import_preview(&bytes).map_err(|e| e.to_string())?;
        status(m).map(Some)
    })
}

#[cfg(test)]
mod tests;
