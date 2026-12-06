# Changelog

## 0.1.0-sdk-preview.2 - 2026-12-06

### Features

- Dedicated SDK-native Windows manager installer with embedded first-party runtime assets and separate application identity.
- Import independently distributed declarative developer bundles and request authenticated native sessions with explicit consent.
- Pin supported browser images and runtime assets; the preview targets official Brave 158.1.100.62 x64.

### Fixes

- Serialize native session ownership and recovery to the store writer.
- Retain failed restoration state and expose persistent recovery controls.
- Bound Stop and restoration acknowledgment to ten seconds or the remaining lease, whichever is shorter.
- Reject missing or modified runtime packaging inputs.

### Distribution

- Manager setup EXE, notices, build provenance and checksums are independent of mod releases. No mods are bundled.
- Exact source revision: `94439196cc750f10bb48aefaf0c1f4ff0e9ba05d` in BraveModworks core. The installer is published in the shop release without modifying its executable.
- Fourteen CI checks passed (two expected skips). The final installer has not completed live activation/restoration acceptance. This is an unsigned development prerelease for isolated synthetic testing only, not an alpha or everyday-profile release.
