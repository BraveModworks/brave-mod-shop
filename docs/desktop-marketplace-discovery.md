# Desktop marketplace discovery

The native desktop manager requests public listing metadata from the fixed HTTPS marketplace origin. Discover shows published listings, an empty catalog, or an explicit service error. Open a listing to view its description, source repository, and published release notes. The browser-only development preview includes a labeled sample catalog.

The native commands accept a bounded page offset or a canonical listing ID. Each request uses normal TLS certificate validation, refuses redirects, and caps the response size and time. The manager checks the API version and catalogue feature flag before browsing or opening a listing. Search filters loaded entries locally. The service receives the selected listing ID and standard request metadata such as the network address.

Listing data is display-only. Author attribution is a claim. A backend response, a repository link, or a feature flag never authorizes an install or proves compatibility. These read commands don't download packages or activate mods. Installing is a separate command: it downloads one selected version, checks its SHA-256 and SDK rules, and asks for confirmation before importing it as a disabled, unsigned preview. A trusted production installation separately requires an independently authenticated signed registry, pinned root, protected verification cache, exact package validation, revocation checks, permission consent, and qualified native recovery.

The [catalog verifier's marketplace transport](native-tuf-verifier.md#marketplace-metadata-transport) can fetch test catalog metadata from the marketplace and request a download ticket after verifying the exact selected package. The qualification store keeps the installed package disabled.

## Mod update checks

The desktop compares each installed mod with its marketplace listing, one request at a time. It checks when the manager opens, every six hours, or daily and after a Brave Release change, as chosen in setup or **Settings › Updates**. **Don't check** stops automatic checks; **Check for updates** on the **Updates** page still works. Checks run only while the manager is running, including with its window closed to the notification area.

- Each check sends the ID of every installed mod, including bundles imported from disk. Mod versions, settings and browser data are not sent.
- A check stops after three failed lookups. Automatic checks wait 30 minutes after a failed check. Mods that couldn't be read are reported, not treated as up to date.
- A result never installs anything. Each update uses the same download, digest check and confirmation as a new install, and the mod's settings return to their defaults.
- Version comparison relies on the marketplace response over HTTPS. It isn't a signed-catalog, revocation or rollback check.

The desktop keeps developer bundles in the local preview store, where **Stop preview** ends the current preview session.

See [Marketplace](marketplace.md) and [Package update trust](package-update-trust.md).
