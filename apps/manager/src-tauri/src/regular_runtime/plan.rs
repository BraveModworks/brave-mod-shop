//! Resolve only claims proven by re-opening installed SDK packages. A review
//! never grants ownership. Activation repeats it under the store writer lock.
use super::RegularStatus;
use crate::Res;
use bms_manager::{supports_native_tab_policy, PreviewManager};
use bms_sdk::{compose_theme, ThemeClaim, ThemePolicy, ValidatedMod};
use serde::{Deserialize, Serialize};

const CHANGED: &str = "native.selectionChanged";

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Member {
    pub id: String,
    pub sha256: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Claim {
    Layout,
    Theme,
    Surface,
    Accent,
}

pub(crate) fn claim(package: &ValidatedMod) -> Option<Claim> {
    if supports_native_tab_policy(package) {
        return Some(Claim::Layout);
    }
    if package.capabilities() != ["ui.theme"]
        || package.settings().next().is_some()
        || package.form_settings().is_some()
        || package.theme().is_none()
    {
        return None;
    }
    Some(match package.theme_claim()? {
        ThemeClaim::Whole => Claim::Theme,
        ThemeClaim::Surface => Claim::Surface,
        ThemeClaim::Accent => Claim::Accent,
    })
}

#[derive(Debug, Eq, PartialEq, Serialize)]
struct Conflict {
    slot: Claim,
    ids: Vec<String>,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
struct Blocked {
    id: String,
    reason: &'static str,
}

#[derive(Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) struct Review {
    conflicts: Vec<Conflict>,
    blocked: Vec<Blocked>,
    effective: Vec<Member>,
    #[serde(skip)]
    pub(super) theme: Option<ThemePolicy>,
}

impl Review {
    pub(super) fn approved(self, layout: &str) -> Res<ApprovedSet> {
        if !self.blocked.is_empty()
            || !self.conflicts.is_empty()
            || self.effective.first().is_none_or(|m| m.id != layout)
        {
            return Err(CHANGED.into());
        }
        Ok(ApprovedSet {
            members: self.effective,
            theme: self.theme,
        })
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct ApprovedSet {
    pub members: Vec<Member>,
    pub theme: Option<ThemePolicy>,
}

struct Candidate {
    member: Member,
    claim: Claim,
    colors: Option<(ThemeClaim, ThemePolicy)>,
}

pub(super) fn review(
    manager: &PreviewManager,
    requested: &[Member],
    revision: u64,
    status: &RegularStatus,
) -> Res<Review> {
    if revision != manager.revision()
        || manager.safe_mode()
        || manager.active_preview().is_some()
        || requested.len() > manager.entries().len()
    {
        return Err(CHANGED.into());
    }
    let mut sorted = requested.to_vec();
    sorted.sort_unstable_by(|a, b| a.id.cmp(&b.id));
    if sorted.windows(2).any(|w| w[0].id == w[1].id) {
        return Err(CHANGED.into());
    }
    let mut result = Review::default();
    let mut candidates = Vec::new();
    for member in sorted {
        manager
            .read_exact_disabled_preview(&member.id, &member.sha256)
            .map_err(|_| CHANGED)?;
        let package = manager.inspect_preview(&member.id).map_err(|_| CHANGED)?;
        let eligible = status.compatibility == "compatible"
            && package
                .capabilities()
                .iter()
                .all(|cap| status.capabilities.contains(cap));
        let Some(claim) = claim(&package).filter(|_| eligible) else {
            result.blocked.push(Blocked {
                id: member.id,
                reason: "unsupported",
            });
            continue;
        };
        if claim == Claim::Layout {
            manager
                .read_exact_tab_preview_with_options(&member.id, &member.sha256, revision)
                .map_err(|_| CHANGED)?;
        }
        candidates.push(Candidate {
            member,
            claim,
            colors: package.theme_claim().zip(package.theme()),
        });
    }
    resolve(&mut result, candidates);
    Ok(result)
}

fn resolve(result: &mut Review, mut candidates: Vec<Candidate>) {
    // Stable presentation order only. Nothing here chooses between competitors.
    candidates.sort_by(|a, b| {
        (a.claim != Claim::Layout, &a.member.id).cmp(&(b.claim != Claim::Layout, &b.member.id))
    });
    for slot in [Claim::Layout, Claim::Surface, Claim::Accent] {
        let ids: Vec<_> = candidates
            .iter()
            .filter(|c| c.claim == slot || (slot != Claim::Layout && c.claim == Claim::Theme))
            .map(|c| c.member.id.clone())
            .collect();
        if ids.len() > 1 {
            result.conflicts.push(Conflict { slot, ids });
        }
    }
    if !result.conflicts.is_empty() {
        return;
    }
    let colors: Vec<_> = candidates.iter().filter_map(|c| c.colors).collect();
    if !colors.is_empty() {
        let reason = if !candidates.iter().any(|c| c.claim == Claim::Layout) {
            Some("layoutRequired")
        } else if let Ok(theme) = compose_theme(&colors) {
            result.theme = Some(theme);
            None
        } else {
            Some("contrast")
        };
        if let Some(reason) = reason {
            result
                .blocked
                .extend(
                    candidates
                        .iter()
                        .filter(|c| c.claim != Claim::Layout)
                        .map(|c| Blocked {
                            id: c.member.id.clone(),
                            reason,
                        }),
                );
        }
    }
    if result.blocked.is_empty() {
        result.effective = candidates.into_iter().map(|c| c.member).collect();
    }
}

#[cfg(all(test, windows))]
mod tests;
