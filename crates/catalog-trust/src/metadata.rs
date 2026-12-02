//! Bounded metadata profile for the offline verifier. Authentication remains
//! exclusively the responsibility of the upstream TUF implementation.
use crate::{digest, refuse, strict_json, valid_digest, Result};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use tough::Bytes;

pub(crate) const MAX_METADATA: usize = 1024 * 1024;
pub(crate) const MAX_ROLES: usize = 16;
const MAX_VERSION: u64 = 9_007_199_254_740_991;

pub(crate) fn version(value: &Value) -> Result<u64> {
    value
        .as_u64()
        .filter(|v| (1..=MAX_VERSION).contains(v))
        .ok_or_else(|| refuse("invalid metadata version"))
}

fn role_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && name.split('.').all(|part| {
            !part.is_empty()
                && part.as_bytes()[0].is_ascii_lowercase()
                && !part.ends_with('-')
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

fn object(value: &Value) -> Result<&Map<String, Value>> {
    value
        .as_object()
        .ok_or_else(|| refuse("expected metadata object"))
}

fn bounded_array(value: &Value, max: usize) -> Result<&[Value]> {
    value
        .as_array()
        .filter(|a| a.len() <= max)
        .map(Vec::as_slice)
        .ok_or_else(|| refuse("metadata array exceeds profile"))
}

fn bounded_object(value: &Value, max: usize) -> Result<&Map<String, Value>> {
    let map = object(value)?;
    if map.len() > max {
        return Err(refuse("metadata object exceeds profile"));
    }
    Ok(map)
}

pub(crate) fn signed(bytes: &[u8]) -> Result<Value> {
    if bytes.is_empty() || bytes.len() > MAX_METADATA {
        return Err(refuse("metadata size outside profile"));
    }
    let value = strict_json::decode(bytes)?;
    let payload = value
        .get("signed")
        .ok_or_else(|| refuse("missing signed metadata"))?;
    version(&payload["version"])?;
    if bounded_array(&value["signatures"], 64)?.is_empty() {
        return Err(refuse("missing metadata signatures"));
    }
    object(payload)?;
    Ok(payload.clone())
}

pub(crate) fn root(bytes: &[u8]) -> Result<()> {
    let payload = signed(bytes)?;
    if payload["_type"] != "root" || payload["consistent_snapshot"] != true {
        return Err(refuse("consistent-snapshot root required"));
    }
    bounded_object(&payload["keys"], 64)?;
    Ok(())
}

fn parse_name(name: &str) -> Result<(&str, Option<u64>)> {
    if name == "timestamp.json" {
        return Ok(("timestamp", None));
    }
    let (number, role) = name
        .strip_suffix(".json")
        .and_then(|stem| stem.split_once('.'))
        .ok_or_else(|| refuse("noncanonical metadata filename"))?;
    let v = number
        .parse::<u64>()
        .ok()
        .filter(|v| (1..=MAX_VERSION).contains(v) && v.to_string() == number)
        .ok_or_else(|| refuse("noncanonical metadata version"))?;
    if !role_name(role) || role == "timestamp" {
        return Err(refuse("invalid metadata role filename"));
    }
    Ok((role, Some(v)))
}

fn check_binding(name: &str, meta: &Value, files: &BTreeMap<String, Bytes>) -> Result<()> {
    let stem = name
        .strip_suffix(".json")
        .filter(|n| role_name(n))
        .ok_or_else(|| refuse("invalid metadata binding name"))?;
    let v = version(&meta["version"])?;
    let len = meta["length"]
        .as_u64()
        .filter(|n| (1..=MAX_METADATA as u64).contains(n))
        .ok_or_else(|| refuse("missing or oversized signed metadata length"))?;
    let hash = meta["hashes"]["sha256"]
        .as_str()
        .filter(|h| valid_digest(h))
        .ok_or_else(|| refuse("missing signed metadata hash"))?;
    let path = format!("metadata/{v}.{stem}.json");
    let bytes = files
        .get(&path)
        .ok_or_else(|| refuse("missing bound metadata"))?;
    if bytes.len() as u64 != len || digest(bytes) != hash {
        return Err(refuse(
            "metadata bytes do not match length and hash binding",
        ));
    }
    Ok(())
}

fn check_meta(role: &str, payload: &Value, files: &BTreeMap<String, Bytes>) -> Result<()> {
    let bindings = bounded_object(&payload["meta"], MAX_ROLES + 1)?;
    if role == "timestamp" {
        if bindings.len() != 1 || !bindings.contains_key("snapshot.json") {
            return Err(refuse("invalid timestamp snapshot binding"));
        }
    } else if !bindings.contains_key("targets.json") {
        return Err(refuse("missing top-level targets binding"));
    }
    for (name, meta) in bindings {
        if role == "snapshot"
            && matches!(
                name.as_str(),
                "root.json" | "timestamp.json" | "snapshot.json"
            )
        {
            return Err(refuse("invalid snapshot role binding"));
        }
        check_binding(name, meta, files)?;
    }
    Ok(())
}

fn check_targets(role: &str, payload: &Value) -> Result<()> {
    bounded_object(&payload["targets"], 256)?;
    let delegations = &payload["delegations"];
    if delegations.is_null() {
        return Ok(());
    }
    if role != "targets" {
        return Err(refuse("nested delegations are outside the offline profile"));
    }
    bounded_object(&delegations["keys"], 64)?;
    let roles = bounded_array(&delegations["roles"], MAX_ROLES)?;
    let mut names = BTreeSet::new();
    for role in roles {
        let name = role["name"]
            .as_str()
            .filter(|n| role_name(n))
            .ok_or_else(|| refuse("invalid delegated role name"))?;
        if matches!(name, "root" | "timestamp" | "snapshot" | "targets")
            || !names.insert(name)
            || role["terminating"] != true
        {
            return Err(refuse("invalid delegated role profile"));
        }
        // The offline reader never fetches delegated package targets. The
        // production installer must also validate exact mod-ID path scopes.
        bounded_array(&role["keyids"], 64)?;
        bounded_array(&role["paths"], 32)?;
    }
    Ok(())
}

pub(crate) fn check_fetch(name: &str, bytes: &[u8], files: &BTreeMap<String, Bytes>) -> Result<()> {
    let (role, expected_version) = parse_name(name)?;
    let payload = signed(bytes)?;
    let kind = match role {
        "root" | "timestamp" | "snapshot" => role,
        _ => "targets",
    };
    if payload["_type"] != kind
        || expected_version.is_some_and(|v| payload["version"].as_u64() != Some(v))
    {
        return Err(refuse("metadata role or filename version mismatch"));
    }
    match kind {
        "root" => root(bytes),
        "timestamp" | "snapshot" => check_meta(role, &payload, files),
        _ => check_targets(role, &payload),
    }
}

pub(crate) fn is_root_request(name: &str) -> bool {
    matches!(parse_name(name), Ok(("root", Some(_))))
}
