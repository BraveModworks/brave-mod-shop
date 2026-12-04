//! Fixed-origin catalog transport and download of exact reviewed packages.
//! HTTPS responses do not confer catalog or package authority.

mod catalog;
use crate::{refuse, selection::Selected, strict_json, Result};
use reqwest::{header, redirect::Policy, Client, Response, StatusCode, Url};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::time::Duration;
use uuid::Uuid;

const ORIGIN: &str = "https://bravemodworks.rrmtools.uk/";
const MAX_VERSION_RESPONSE: usize = 1024 * 1024;
const MAX_VERSIONS: usize = 100;
const MAX_TICKET_RESPONSE: usize = 2048;

/// Supplies package bytes once the pinned catalog has authenticated the exact
/// selection. Uses HTTPS on the fixed marketplace origin and refuses redirects.
pub struct MarketplacePackages {
    client: Client,
    origin: Url,
}

#[derive(Deserialize)]
struct Version {
    id: Uuid,
    version: String,
    sha256: String,
    byte_length: u64,
}

#[derive(Serialize)]
struct TicketRequest {
    request_id: String,
    source: &'static str,
}

#[derive(Deserialize)]
struct Ticket {
    id: Uuid,
}

impl MarketplacePackages {
    pub fn new() -> Result<Self> {
        Self::with_origin(Url::parse(ORIGIN).map_err(|_| refuse("invalid marketplace origin"))?)
    }

    fn with_origin(origin: Url) -> Result<Self> {
        let client = Client::builder()
            .https_only(origin.scheme() == "https")
            .redirect(Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|_| refuse("marketplace connection unavailable"))?;
        Ok(Self { client, origin })
    }

    fn endpoint(&self, segments: &[&str]) -> Result<Url> {
        let mut url = self.origin.clone();
        url.path_segments_mut()
            .map_err(|_| refuse("invalid marketplace endpoint"))?
            .clear()
            .extend(segments);
        Ok(url)
    }

    pub(crate) async fn fetch(&self, selected: &Selected) -> Result<Vec<u8>> {
        let versions_url = self.endpoint(&["v1", "mods", &selected.id, "versions"])?;
        let versions = self
            .client
            .get(versions_url)
            .send()
            .await
            .map_err(unavailable)?;
        let versions = read_json(versions, MAX_VERSION_RESPONSE).await?;
        let version = match_version(versions, selected)?;

        let ticket_url = self.endpoint(&["v1", "versions", &version.to_string(), "download"])?;
        let request = TicketRequest {
            request_id: Uuid::new_v4().to_string(),
            source: "desktop",
        };
        let ticket = self
            .client
            .post(ticket_url)
            .json(&request)
            .send()
            .await
            .map_err(unavailable)?;
        let ticket: Ticket = read_json(ticket, MAX_TICKET_RESPONSE).await?;
        if ticket.id.is_nil() {
            return Err(refuse("invalid marketplace ticket"));
        }

        let download_url = self.endpoint(&["v1", "downloads", &ticket.id.to_string()])?;
        let response = self
            .client
            .get(download_url)
            .send()
            .await
            .map_err(unavailable)?;
        let length =
            usize::try_from(selected.length).map_err(|_| refuse("invalid package size"))?;
        read_response(response, "application/octet-stream", length).await
    }
}

fn unavailable(_: reqwest::Error) -> crate::VerifyError {
    refuse("marketplace download unavailable")
}

fn match_version(versions: Vec<Version>, selected: &Selected) -> Result<Uuid> {
    if versions.len() > MAX_VERSIONS {
        return Err(refuse("marketplace returned too many versions"));
    }
    let mut same_version = versions
        .into_iter()
        .filter(|v| v.version == selected.version);
    let version = same_version
        .next()
        .ok_or_else(|| refuse("reviewed package unavailable"))?;
    if same_version.next().is_some()
        || version.id.is_nil()
        || version.sha256 != selected.sha256
        || version.byte_length != selected.length
    {
        return Err(refuse(
            "marketplace version differs from the reviewed package",
        ));
    }
    Ok(version.id)
}

async fn read_json<T: DeserializeOwned>(response: Response, max: usize) -> Result<T> {
    let bytes = read_response(response, "application/json", max).await?;
    serde_json::from_value(strict_json::decode(&bytes)?)
        .map_err(|_| refuse("invalid marketplace response"))
}

async fn read_response(mut response: Response, content_type: &str, max: usize) -> Result<Vec<u8>> {
    if response.status() != StatusCode::OK {
        return Err(refuse("marketplace download unavailable"));
    }
    let kind = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next());
    if !kind.is_some_and(|kind| kind.trim().eq_ignore_ascii_case(content_type))
        || response
            .content_length()
            .is_some_and(|length| length > max as u64)
    {
        return Err(refuse("unexpected marketplace response type or size"));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(unavailable)? {
        if chunk.len() > max.saturating_sub(bytes.len()) {
            return Err(refuse("marketplace response exceeded its limit"));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests;
