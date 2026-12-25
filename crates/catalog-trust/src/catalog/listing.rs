//! Plain-text projections of reviewed author claims.
use crate::{refuse, valid_digest, Result};
use icu_properties::{props::GeneralCategory, CodePointMapData};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

/// One package can cover both; authors never publish per-platform files.
const PLATFORMS: [&str; 2] = ["windows-x64", "linux-x64"];

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AuthorClaim {
    pub name: String,
    pub role: AuthorRole,
    #[serde(default, deserialize_with = "present_string")]
    pub github: Option<String>,
}

#[derive(Debug, Clone, Ord, PartialOrd, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AuthorRole {
    Author,
    Maintainer,
    Contributor,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Category {
    Tabs,
    Toolbar,
    Appearance,
    Productivity,
    Accessibility,
    Other,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AuthorCompatibility {
    pub platforms: Vec<String>,
    pub tested_brave_builds: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthorListing {
    pub authors: Vec<AuthorClaim>,
    pub summary: String,
    pub description: String,
    pub category: Category,
    pub tags: Vec<String>,
    pub repository: String,
    pub compatibility: AuthorCompatibility,
    pub data_use: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Listing {
    schema_version: u32,
    authors: Vec<AuthorClaim>,
    summary: String,
    description: String,
    category: Category,
    tags: Vec<String>,
    repository: String,
    documentation_path: String,
    changelog_path: String,
    compatibility: AuthorCompatibility,
    data_use: String,
    #[serde(default)]
    screenshots: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    path: String,
    bytes: u64,
    sha256: String,
}

fn present_string<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<String>, D::Error> {
    String::deserialize(d).map(Some)
}

pub(super) fn text(value: &str, limit: usize, multiline: bool) -> bool {
    let categories = CodePointMapData::<GeneralCategory>::new();
    !value.trim().is_empty()
        && value.chars().count() <= limit
        && value.chars().all(|c| {
            (multiline && c == '\n')
                || !matches!(
                    categories.get(c),
                    GeneralCategory::Control
                        | GeneralCategory::Format
                        | GeneralCategory::PrivateUse
                        | GeneralCategory::Unassigned
                )
        })
}

fn login(value: &str) -> bool {
    value.len() <= 39
        && value
            .split('-')
            .all(|part| !part.is_empty() && part.bytes().all(|c| c.is_ascii_alphanumeric()))
}

fn repository(value: &str) -> bool {
    value.split_once('/').is_some_and(|(owner, name)| {
        login(owner)
            && name.len() <= 100
            && name
                .as_bytes()
                .first()
                .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
            && !name.ends_with('.')
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
    })
}

fn authors_valid(authors: &[AuthorClaim]) -> bool {
    let mut seen = BTreeSet::new();
    (1..=16).contains(&authors.len())
        && authors
            .iter()
            .any(|author| author.role == AuthorRole::Author)
        && authors.iter().all(|author| {
            let github = author.github.as_deref();
            text(&author.name, 80, false)
                && github.is_none_or(login)
                && seen.insert((
                    author.name.to_lowercase(),
                    &author.role,
                    github.map(str::to_ascii_lowercase),
                ))
        })
}

fn valid_tag(value: &str) -> bool {
    value.len() <= 32
        && value.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        })
}

pub(super) fn brave_build(value: &str) -> bool {
    let parts: Vec<_> = value.split('.').collect();
    value.len() <= 40
        && (3..=4).contains(&parts.len())
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|c| c.is_ascii_digit()))
}

fn unique(values: &[String], limit: usize, valid: fn(&str) -> bool) -> bool {
    values.len() <= limit
        && values.iter().all(|value| valid(value))
        && values.iter().collect::<BTreeSet<_>>().len() == values.len()
}

fn path_segment(part: &str) -> bool {
    let upper = part.to_ascii_uppercase();
    let device = upper
        .strip_prefix("COM")
        .or_else(|| upper.strip_prefix("LPT"))
        .is_some_and(|suffix| matches!(suffix.as_bytes(), [b'1'..=b'9']));
    !device
        && !matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && part
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && part
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
}

fn doc_path(path: &str) -> bool {
    matches!(path, "README.md" | "CHANGELOG.md")
        || (path.len() <= 160
            && path
                .strip_prefix("docs/")
                .and_then(|p| p.strip_suffix(".md"))
                .is_some_and(|p| p.split('/').all(path_segment)))
}

fn require_documents(files: Vec<Value>, listing: &Listing) -> Result<()> {
    let mut expected = BTreeSet::from([
        listing.documentation_path.as_str(),
        listing.changelog_path.as_str(),
    ]);
    for raw in files {
        let doc: Document =
            serde_json::from_value(raw).map_err(|_| refuse("invalid reviewed document record"))?;
        if !expected.remove(doc.path.as_str())
            || !(1..=65_536).contains(&doc.bytes)
            || !valid_digest(&doc.sha256)
        {
            return Err(refuse("invalid reviewed document inventory"));
        }
    }
    if !expected.is_empty() {
        return Err(refuse("missing reviewed document"));
    }
    Ok(())
}

pub(super) fn parse(raw: Value, files: Vec<Value>, chooser: bool) -> Result<AuthorListing> {
    let listing: Listing =
        serde_json::from_value(raw).map_err(|_| refuse("invalid reviewed listing fields"))?;
    let compat = &listing.compatibility;
    if listing.schema_version != 1
        || !listing.screenshots.is_empty()
        || !authors_valid(&listing.authors)
        || !text(&listing.summary, 160, false)
        || !text(&listing.description, 8000, true)
        || !text(&listing.data_use, 1000, true)
        || !unique(&listing.tags, 10, valid_tag)
        || !repository(&listing.repository)
        || !doc_path(&listing.documentation_path)
        || !doc_path(&listing.changelog_path)
        || compat.platforms.is_empty()
        || !unique(&compat.platforms, PLATFORMS.len(), |p| {
            PLATFORMS.contains(&p)
        })
        || !unique(&compat.tested_brave_builds, 32, brave_build)
        || (chooser && !compat.tested_brave_builds.is_empty())
    {
        return Err(refuse("reviewed listing outside presentation policy"));
    }
    require_documents(files, &listing)?;
    Ok(AuthorListing {
        authors: listing.authors,
        summary: listing.summary,
        description: listing.description,
        category: listing.category,
        tags: listing.tags,
        repository: listing.repository,
        compatibility: listing.compatibility,
        data_use: listing.data_use,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn accepts(platforms: Value) -> bool {
        let digest = "0".repeat(64);
        let raw = json!({
            "schemaVersion": 1,
            "authors": [{"name": "Example", "role": "author"}],
            "summary": "Synthetic",
            "description": "Synthetic",
            "category": "tabs",
            "tags": [],
            "repository": "example-owner/example-mod",
            "documentationPath": "README.md",
            "changelogPath": "CHANGELOG.md",
            "compatibility": {"platforms": platforms, "testedBraveBuilds": []},
            "dataUse": "None.",
            "screenshots": [],
        });
        let files = ["README.md", "CHANGELOG.md"]
            .map(|path| json!({"path": path, "bytes": 1, "sha256": digest}));
        parse(raw, files.to_vec(), false).is_ok()
    }

    #[test]
    fn one_listing_may_name_windows_linux_or_both() {
        for good in [
            json!(["windows-x64"]),
            json!(["linux-x64"]),
            json!(["windows-x64", "linux-x64"]),
        ] {
            assert!(accepts(good));
        }
        for bad in [
            json!([]),
            json!(["macos-arm64"]),
            json!(["linux-x64", "linux-x64"]),
        ] {
            assert!(!accepts(bad));
        }
    }
}
