//! Anonymous, display-only marketplace discovery. Nothing returned here can
//! authorize a package, change the trust cache, or activate a browser mod.
use reqwest::{redirect::Policy, Client, Url};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    collections::HashSet,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::Duration,
};

const ORIGIN: &str = "https://bravemodworks.rrmtools.uk";
const PAGE_SIZE: u32 = 20;
const MAX_OFFSET: u32 = 10_000;
const MAX_JSON: usize = 2 * 1024 * 1024;
static PAGE_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static LISTING_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static STATUS_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static SHARED_CLIENT: Mutex<Option<Client>> = Mutex::new(None);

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
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MarketplacePage {
    listings: Vec<Listing>,
    next_offset: Option<u32>,
}

#[derive(Debug, Deserialize, Serialize)]
struct ReleaseNote {
    version: String,
    changelog: Option<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct ListingDetails {
    listing: Listing,
    releases: Option<Vec<ReleaseNote>>,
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

fn valid_id(id: &str) -> bool {
    let id = id.as_bytes();
    (1..=128).contains(&id.len())
        && id[0].is_ascii_alphanumeric()
        && id
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(b))
}

fn listing_url(id: &str) -> Result<Url> {
    if !valid_id(id) {
        return Err(MarketplaceError::InvalidListing);
    }
    Ok(endpoint(&format!("/v1/mods/{id}")))
}

fn append_bounded(body: &mut Vec<u8>, chunk: &[u8]) -> Result<()> {
    if chunk.len() > MAX_JSON.saturating_sub(body.len()) {
        return Err(MarketplaceError::InvalidResponse);
    }
    body.extend_from_slice(chunk);
    Ok(())
}

async fn read_json<T: DeserializeOwned>(client: &Client, url: Url) -> Result<T> {
    let mut response = client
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
    if !json
        || response
            .content_length()
            .is_some_and(|n| n > MAX_JSON as u64)
    {
        return Err(MarketplaceError::InvalidResponse);
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| MarketplaceError::Unavailable)?
    {
        append_bounded(&mut body, &chunk)?;
    }
    serde_json::from_slice(&body).map_err(|_| MarketplaceError::InvalidResponse)
}

fn check_features(features: Features) -> Result<MarketplaceStatus> {
    if features.api_version != 1 || !features.catalogue {
        return Err(MarketplaceError::Unsupported);
    }
    Ok(MarketplaceStatus {
        distribution_advertised: features.downloads && features.registry_publication,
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

fn plain_text(value: &str, min: usize, max: usize, multiline: bool) -> bool {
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

#[cfg(test)]
mod tests;
