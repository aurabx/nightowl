# Changelog

All notable changes to NightOwl are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- **Automatic updates.** NightOwl checks GitHub Releases for a newer version each time it starts. When one is found, a banner offers to install it and restart. The **About** page has a **Check for updates** button. Every update must match NightOwl's signing key before it installs. Installing restarts the app, which stops the DICOM listener and any transfer in progress. The in-app update covers the macOS app, the Windows installers, and the Linux AppImage. Linux `.deb` and `.rpm` installs and development builds do not check for updates. Installing checks that the newest release is still the one the banner showed.

### Changed
- The `publish` workflow signs the updater bundles and attaches `latest.json` to each release. It fails before publishing if `latest.json` omits a platform.

## [1.0.0] — 2026-12-04

### Added
- **Overview page.** The new default page and first sidebar entry. It shows listener and MCP status, 24-hour activity, a live activity feed, peer echo health, recent studies and today's worklist. It sends no DICOM traffic on load. A first-run checklist shows until a peer exists and a study is indexed.

### Changed
- The `publish` workflow uses this file's version section as the GitHub release notes. It fails if the section is missing.

### Fixed
- `make dev` and `make web` pick a free Vite port from 5173 upward instead of failing when 5173 is busy.
- Debug builds move to a free DICOM or MCP port when the configured one is busy. Release builds never move a port.

## [0.7.0] — 2026-12-04

### Added
- **Require matching called AE Title** setting. When on, NightOwl rejects any association addressed to an AE Title other than its own Local AE Title. The Activity log names the rejected AE Title. Off by default. Turn it on to catch a peer that has NightOwl's AE Title wrong. Set it in Settings, `nightowl-cli config show`, or the MCP `get_config` tool (`strict_called_ae` in `config.json`).

### Changed
- The minimum supported Rust version is now 1.89 (was 1.77).
- The `publish` workflow declares least-privilege permissions. A `CODEOWNERS` entry covers `.github/`.
- The `publish` workflow runs only on `v*` tag pushes. It no longer runs on pushes to `main`.

### Security
- Bumped `rmcp` from 1.7 to 3.9 and `rusqlite` from 0.39 to 0.41. The MCP tool surface is unchanged.
- Bumped `vite` from 7.3.3 to 7.3.8 to pick up the fix for GHSA-p4f5-76q4-ffq7. Vite is a build-time dependency only.

## [0.6.2] — 2026-11-22

### Security
- Bumped `vite` from 7.3.3 to 7.3.8 to pick up the fix for GHSA-p4f5-76q4-ffq7. Vite is a build-time dependency only.

### Changed
- The `publish` workflow now declares least-privilege permissions (`contents: read` at the workflow level, with `contents: write` only on the job that creates the draft release). A `CODEOWNERS` entry now covers `.github/`.

## [0.6.1] — 2026-11-10

### Security
- Bumped `rmcp` from 1.7 to 3.9 and `rusqlite` from 0.39 to 0.41 to pick up upstream security fixes. The MCP server code in `core/mcp.rs` was adapted to the rmcp 3.x API; the MCP tool surface is unchanged.

### Changed
- The minimum supported Rust version is now 1.89 (was 1.77), as required by the updated dependencies.

## [0.6.0] — 2026-09-13

### Added
- SCU-side C-GET. NightOwl can now initiate a C-GET against a configured peer and pull matching SOP Instances back into the local store over the same association. The SCU page has a new **C-GET** operation next to C-MOVE; a matching `scu_get` MCP tool and `nightowl-cli scu get` subcommand are exposed for automation. Received instances are ingested via the same code path as the SCP-side C-STORE, so they become searchable in the local store immediately. The result reports completed / failed sub-operation counts and the list of received SOP Instance UIDs (which C-MOVE cannot give you). Verified end-to-end against DCMTK's `dcmqrscp`.

### Changed
- Bumped the `dicom-rs` crate ecosystem (dicom-object / dicom-core / dicom-dictionary-std / dicom-encoding / dicom-ul / dicom-transfer-syntax-registry) from 0.9 to 0.10. Needed for `ClientAssociationOptions::with_role_selection`, which the SCU-side C-GET uses to advertise SCP-role Storage presentation contexts. The 0.10 API surface was source-compatible with NightOwl's use — no other changes required.

## [0.5.0] — 2026-07-19

### Added
- Peer management via MCP. Three new MCP tools — `create_peer`, `update_peer`, `delete_peer` — let an external MCP client create, edit and remove configured DICOM peers, alongside the existing read-only `list_peers`. Validation (non-empty name, valid AE Title, non-empty host, non-zero port, duplicate AE Title rejection) is identical to the Peers page and the Tauri commands of the same name — both call the same `PeerStore`.

## [0.4.0] — 2026-06-09

### Added
- Install the CLI from the app. A new **Command Line** tab installs a `nightowl-cli` command on your `PATH` with one click, and shows live install status (installed / stale / not installed) plus the binary and install paths. On macOS and Linux it symlinks `/usr/local/bin/nightowl-cli` (or `~/.local/bin/nightowl-cli` when the former is not writable) to the app binary. On Windows it copies the bundled `nightowl-cli.exe` into `%LOCALAPPDATA%\Programs\NightOwl\bin\` and prepends that directory to the per-user `PATH` (`HKCU\Environment\Path`), broadcasting the change so running shells can pick it up. **Uninstall** removes only an entry that points back at NightOwl.
- DICOM file inspector. A new **Inspect** page lets you drag a DICOM Part-10 file onto a dropzone to read its file-meta header (transfer syntax, media storage SOP class / instance UID) and a filterable tree of every data element (tag, keyword, VR, length, value). Sequences are recursive — expand a sequence to drill into its items and nested elements. The same capability is exposed as the `read_dicom_file` MCP tool and the `nightowl-cli inspect file <path>` subcommand. Binary elements (pixel data included) report a byte length and are never read into a value, so the output stays small regardless of image size; long text values are truncated for display.

### Changed
- The desktop binary now doubles as the CLI. The command surface moved out of the `nightowl-cli` crate into `nightowl_lib::cli`; the desktop binary dispatches to it when invoked under the `nightowl-cli` name (or with a CLI verb), and the `nightowl-cli` crate is now a thin shim that forwards to the same entrypoint. This is what lets the Command Line tab install the CLI by symlinking the already-signed app binary, and it resolves the 0.3.1 "Known follow-up": the CLI now ships *inside* the desktop app rather than needing a separate release artifact, so no extra binary is bundled into the macOS `.app` and the x86_64 codesign path is unaffected.

## [0.3.1] — 2026-06-09

### Fixed
- macOS x86_64 release builds no longer fail at codesign. In 0.3.0,
  `nightowl-cli` was a second `[[bin]]` in the `nightowl` package, so
  Tauri's bundler copied both binaries into `NightOwl.app/Contents/MacOS/`.
  On Intel runners, `codesign` rejected the parent binary because the
  inner `nightowl-cli` subcomponent had no signature yet ("code object
  is not signed at all"). arm64 happened to win the signing-order race
  but Intel did not.
- Promoted the repo to a Cargo workspace with two members: `src-tauri`
  (the Tauri desktop crate) and `nightowl-cli` (the standalone CLI
  crate). The `.app` bundle now contains only the desktop binary; the
  CLI is built into the workspace `target/` and is no longer pulled
  into the macOS app bundle.

### Changed
- `make check` / `make test` / `make lint` now run across both
  workspace members via `cargo --workspace`.
- `Cargo.lock` lives at the workspace root; the old
  `src-tauri/Cargo.lock` has been removed.

### Known follow-up
- `nightowl-cli` is not yet uploaded as a release artifact. The macOS
  `.app` and Windows / Linux installers are unaffected. Tracking a
  separate workflow change to ship the CLI binaries alongside the
  desktop bundle.

## [0.3.0] — 2026-06-08

### Added
- `nightowl-cli` binary mirroring the MCP tool surface, so the same
  operations exposed to MCP clients can be driven from the shell.

### Documentation
- User-facing README covering install, run, and the CLI/MCP surface.

### Fixed
- Activity log test isolation: `temp_log` now uses `tempfile::TempDir`
  instead of a nanos-suffixed path. Parallel tests previously collided
  on the same nanosecond and shared a SQLite file, producing flaky row
  counts.

### Changed
- Cleared the backlog of clippy warnings (doc list formatting in
  `core.rs` / `lib.rs`, struct-update style in `dimse::build_worklist_query`,
  auto-deref in `peers::write_atomic` call sites). `make lint` is now
  clean. Two internal DIMSE response helpers and the `scu_move_cmd`
  Tauri command opt out of `too_many_arguments` — refactoring those
  signatures was out of scope for the release.

## [0.2.0] — 2026-06-07

### Fixed
- Capture pre-`setup` panics on every platform. A startup breadcrumb
  (`startup-breadcrumb.log`) is written at the top of `run()` and a
  `std::panic::set_hook` writes panic location + payload to
  `early-panic.log` before `panic = "abort"` fast-fails the process.
  Panics inside Tauri's window / webview construction — invisible to
  `report_setup_failure` — are now recorded. Triggered by a Windows
  user reporting a silent crash with exception code `0xc0000409` and
  no `startup-error.log` produced.
- Surface graceful setup failures via `startup-error.log` (in the
  platform app-log directory) and, on macOS, a native dialog via
  `osascript`. Previously a setup failure produced an unsymbolicated
  `SIGABRT` with nothing on stderr when launched from Finder.

### Added
- MIT License.

## [0.1.0] — 2026-05-27

Initial public release. DICOM SCP listener, SCU operations (C-ECHO,
C-FIND, C-MOVE, C-STORE), local SOP Instance store + index, peer
management, Modality Worklist (M11) with DMWL SCP (M12), persistent
activity log, and an opt-in local MCP server exposing read + SCU
tools (M24).

[0.5.0]: https://github.com/aurabx/nightowl/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/aurabx/nightowl/compare/v0.3.1...v0.4.0
[0.3.1]: https://github.com/aurabx/nightowl/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/aurabx/nightowl/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/aurabx/nightowl/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/aurabx/nightowl/releases/tag/v0.1.0
