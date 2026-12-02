# Desktop marketplace discovery

The native desktop manager requests public listing metadata from the fixed HTTPS marketplace origin. Discover shows real returned listings, an empty catalog, or an explicit service error. A browser-only development preview still shows its labeled sample catalog.

The native command accepts only a bounded page offset. Each request checks the API version and catalogue feature flag, uses normal TLS certificate validation, refuses redirects, and caps the response size and time. Search filters already loaded entries locally. No account, browser-profile data, search text, download ticket, or telemetry is sent. Standard request metadata such as the network address remains visible to the service.

Listing data is display-only. Author attribution is a claim. A backend response, a repository link, or a feature flag never authorizes an install or proves compatibility. The desktop manager does not download packages or activate mods through this command. Production installation separately requires an independently authenticated signed registry, pinned root, protected verification cache, exact package validation, revocation checks, permission consent, and qualified native recovery.

The live HTTPS service supports read-only discovery in the desktop manager. An empty catalog is a valid result, and Discover shows it as empty. If the API is unavailable, use **Refresh** or **Retry**.

See [Marketplace](marketplace.md) and [Package update trust](package-update-trust.md).
