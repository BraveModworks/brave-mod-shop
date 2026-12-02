//! Accidental-invocation guard for first-party qualification. CI routing and
//! provider job evidence establish provenance; environment variables are not
//! cryptographic attestations and must not be forged.

fn avrea_name(name: Option<&str>) -> bool {
    name.and_then(|value| value.strip_prefix("avrea-exe-"))
        .is_some_and(|id| {
            id.len() == 32
                && id
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
}

pub(super) fn allows_profile(
    mode: &str,
    actions: Option<&str>,
    environment: Option<&str>,
    runner: Option<&str>,
) -> bool {
    actions == Some("true")
        && match mode {
            "--hosted-ci" => environment == Some("github-hosted"),
            "--avrea-ci" => environment == Some("self-hosted") && avrea_name(runner),
            _ => false,
        }
}

#[cfg(test)]
mod tests {
    use super::allows_profile;

    const AVREA: &str = "avrea-exe-0123456789abcdef0123456789abcdef";

    #[test]
    fn approved_provider_modes_are_distinct() {
        assert!(allows_profile(
            "--hosted-ci",
            Some("true"),
            Some("github-hosted"),
            Some("GitHub Actions"),
        ));
        assert!(allows_profile(
            "--avrea-ci",
            Some("true"),
            Some("self-hosted"),
            Some(AVREA),
        ));
        assert!(!allows_profile(
            "--hosted-ci",
            Some("true"),
            Some("self-hosted"),
            Some(AVREA),
        ));
        assert!(!allows_profile(
            "--avrea-ci",
            Some("true"),
            Some("github-hosted"),
            Some(AVREA),
        ));
    }

    #[test]
    fn persistent_or_unknown_runners_cannot_create_profiles() {
        for runner in [
            None,
            Some("desktop-worker"),
            Some("avrea-exe-"),
            Some("avrea-exe-unverified"),
        ] {
            assert!(!allows_profile(
                "--avrea-ci",
                Some("true"),
                Some("self-hosted"),
                runner,
            ));
        }
        for mode in ["--hosted-ci", "--avrea-ci"] {
            assert!(!allows_profile(
                mode,
                None,
                Some("github-hosted"),
                Some(AVREA),
            ));
            assert!(!allows_profile(mode, Some("true"), None, Some(AVREA)));
        }
        assert!(!allows_profile(
            "--fixture-only",
            Some("true"),
            Some("github-hosted"),
            Some(AVREA),
        ));
    }
}
