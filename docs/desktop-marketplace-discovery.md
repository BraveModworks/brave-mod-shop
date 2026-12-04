# Desktop marketplace discovery

The native desktop manager requests public listing metadata from the fixed HTTPS marketplace origin. Discover shows published listings, an empty catalog, or an explicit service error. Open a listing to view its description, source repository, and published release notes. The browser-only development preview includes a labeled sample catalog.

The native commands accept a bounded page offset or a canonical listing ID. Each request uses normal TLS certificate validation, refuses redirects, and caps the response size and time. The manager checks the API version and catalogue feature flag before browsing or opening a listing. Search filters loaded entries locally. The service receives the selected listing ID and standard request metadata such as the network address.

Listing data is display-only. Author attribution is a claim. A backend response, a repository link, or a feature flag never authorizes an install or proves compatibility. The desktop manager does not download packages or activate mods through this command. Production installation separately requires an independently authenticated signed registry, pinned root, protected verification cache, exact package validation, revocation checks, permission consent, and qualified native recovery.

The [catalog verifier's marketplace transport](native-tuf-verifier.md#marketplace-metadata-transport) can fetch test catalog metadata from the marketplace and request a download ticket after verifying the exact selected package. The qualification store keeps the installed package disabled.

On the desktop **Updates** page, **Check marketplace status** makes a read-only request to see whether the service advertises package distribution. The desktop requires an independently verified signed catalog to check for or install mod updates and to offer update scheduling in setup or Settings. The desktop keeps developer bundles in the local preview store, where **Stop preview** ends the current preview session.

See [Marketplace](marketplace.md) and [Package update trust](package-update-trust.md).
