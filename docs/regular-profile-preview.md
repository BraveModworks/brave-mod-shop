# Regular-profile SDK development candidate

The separately compiled Windows x64 `regular-profile-preview` feature
adds a native runtime path for the installed official Brave and its normal
profile. It is not enabled in the ordinary manager, marketplace or isolated
preview build. It is a review candidate, not qualified everyday use.

The trusted host must independently pin the installed executable, exact
browser image, first-party launcher, adapter and supervisor. The package
is the same declarative SDK bundle. A signed registry binding must
explicitly select both `interactive: true` and `regular_profile: true`.
Neither a disposable binding nor a community package grants this mode.
The development console creates local ephemeral metadata; no production
signing infrastructure is required.

The dedicated host directory is fresh and contains only the approved
launcher, adapter, package, marker and recovery state. Diagnostics stay in
that directory, not in the browsing profile. Existing Brave processes are
refused before launch. The first-party launcher starts the installed browser
without changing its profile selection, preferences, extensions, updater or
security switches. Only the newly owned process can receive an authenticated
package grant; a normal singleton handoff cannot attach to an existing
browser. Release image pins after mapped-image attestation.

The local session requires explicit operator consent and has an eight-hour
upper limit. It is limited to the admitted regular tab strip, with the
existing window, DPI, model and stock-layout restrictions. Unsupported
presentation changes retire policy. Stop or loss of the authenticated
connection requests restoration on the owning UI thread. The retained
process job cannot be forcibly terminated by the controller; a successful
authenticated restoration leaves Brave open. Unverified restoration retains
the recovery latch and requires a normal browser restart. A browser crash or
incomplete layout restoration remains possible.

The normal-profile path needs separate security review and acceptance before
everyday use. Existing isolated qualification is evidence for SDK behavior,
not the new profile lifecycle. No manager integration or production release
authority is implied.
