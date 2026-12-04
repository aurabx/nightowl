//! In-app updates.
//!
//! The app reads `latest.json` from the newest GitHub release. It checks the
//! bundle signature against the public key in `tauri.conf.json` before it
//! installs anything. Nothing installs without a user request: `lib.rs`
//! exposes `check` and `install` as Tauri commands, and the frontend calls
//! `install` only after the user confirms.

use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use tauri::utils::{config::BundleType, platform::bundle_type};
use tauri::AppHandle;
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::core::error::AppError;

/// A release the running app can install. Sent to the frontend as JSON with
/// snake_case field names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UpdateInfo {
    /// Version of the running build.
    pub current_version: String,
    /// Version the update installs.
    pub version: String,
}

/// Reports whether this process can replace itself with a newer build.
///
/// Returns false for debug builds, binaries outside an installer, and `.deb`
/// or `.rpm` packages. The plugin replaces the whole install directory when
/// the binary sits outside a macOS `.app` bundle. It installs `.deb` and
/// `.rpm` packages as root through `pkexec`.
pub fn updates_supported() -> bool {
    if cfg!(debug_assertions) {
        return false;
    }
    // No wildcard arm: a new `BundleType` variant must fail to compile here,
    // so someone decides whether it can update in place.
    match bundle_type() {
        None | Some(BundleType::Deb) | Some(BundleType::Rpm) => false,
        Some(BundleType::App | BundleType::Dmg) => running_from_app_bundle(),
        Some(BundleType::AppImage | BundleType::Msi | BundleType::Nsis) => true,
    }
}

/// Tauri reports the macOS bundle type even for a binary run from a build
/// directory, so the executable must also sit inside an `.app` bundle. If the
/// path cannot be read, updates stay off.
fn running_from_app_bundle() -> bool {
    std::env::current_exe()
        .map(|path| path.to_string_lossy().contains(".app/Contents/MacOS/"))
        .unwrap_or(false)
}

fn ensure_supported() -> Result<(), AppError> {
    if updates_supported() {
        Ok(())
    } else {
        Err(AppError::Update(
            "in-app updates are not available for this build".to_string(),
        ))
    }
}

/// Asks the update endpoint whether a newer release exists.
///
/// Returns `Ok(None)` when the running build is the newest release. Returns
/// `AppError::Update` when updates are not supported in this build, or when
/// the endpoint cannot be reached or its manifest cannot be read.
pub async fn check(app: &AppHandle) -> Result<Option<UpdateInfo>, AppError> {
    ensure_supported()?;
    Ok(fetch_update(app).await?.map(|update| UpdateInfo {
        current_version: update.current_version,
        version: update.version,
    }))
}

/// Set while `install` runs, so a second click cannot start a second download
/// that renames the same app bundle.
static INSTALL_IN_PROGRESS: AtomicBool = AtomicBool::new(false);

/// Downloads the release named by `expected_version`, verifies its signature,
/// installs it, and restarts the app.
///
/// Fails when the newest release is no longer `expected_version`, so the user
/// never installs a build they did not approve. On success the process
/// restarts and this call does not return. The restart stops the DICOM
/// listener and the MCP server, so the caller must have the user's
/// confirmation first.
pub async fn install(app: &AppHandle, expected_version: &str) -> Result<(), AppError> {
    ensure_supported()?;
    if INSTALL_IN_PROGRESS.swap(true, Ordering::SeqCst) {
        return Err(AppError::Update(
            "an update is already being installed".to_string(),
        ));
    }
    let result = install_expected(app, expected_version).await;
    if result.is_err() {
        INSTALL_IN_PROGRESS.store(false, Ordering::SeqCst);
    }
    result
}

async fn install_expected(app: &AppHandle, expected_version: &str) -> Result<(), AppError> {
    let update = fetch_update(app)
        .await?
        .ok_or_else(|| AppError::Update("no update is available to install".to_string()))?;
    ensure_expected_version(expected_version, &update.version)?;

    tracing::info!(version = %update.version, "downloading update");
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|err| AppError::Update(format!("could not install {}: {err}", update.version)))?;

    tracing::info!(version = %update.version, "update installed; restarting");
    app.restart();
}

/// Compares the newest release with the one the user approved.
///
/// The newest release can change between the launch check and the click.
/// Installing a different one would break the version shown in the banner.
fn ensure_expected_version(expected: &str, found: &str) -> Result<(), AppError> {
    if expected == found {
        return Ok(());
    }
    Err(AppError::Update(format!(
        "the newest release is now {found}, not {expected}. Check for updates again before installing"
    )))
}

/// Asks the updater for the newest release. Each call reads the manifest
/// again, so a caller that acts on the result must check its version.
async fn fetch_update(app: &AppHandle) -> Result<Option<Update>, AppError> {
    let updater = app
        .updater()
        .map_err(|err| AppError::Update(format!("updater is not available: {err}")))?;
    updater
        .check()
        .await
        .map_err(|err| AppError::Update(format!("update check failed: {err}")))
}

/// Installs `ring` as rustls' process-wide default crypto provider.
///
/// The plugin does the same when no provider is set, so this call makes the
/// choice explicit at startup. reqwest panics when it builds a client without
/// a provider, which is why the MCP test also calls this. Calling it again is
/// harmless.
pub fn install_tls_provider() {
    // rustls deprecates this provider only because it lacks post-quantum key
    // exchange. The updater needs classical TLS to GitHub, and `ring` avoids
    // the native build that `aws-lc-rs` needs. Revisit if PQ TLS is required.
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    // An error means a provider is already installed, so one is set either
    // way and the error has nothing to act on.
    let _ = provider.install_default();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn install_tls_provider_sets_a_default_and_is_idempotent() {
        install_tls_provider();
        install_tls_provider();
        assert!(rustls::crypto::CryptoProvider::get_default().is_some());
    }

    /// Compiled-in copy of the app config. Reading it here means these tests
    /// fail when the shipped updater settings drift.
    const TAURI_CONF: &str = include_str!("../../tauri.conf.json");

    /// Where `publish.yml` attaches `latest.json` to each release.
    const MANIFEST_URL: &str =
        "https://github.com/aurabx/nightowl/releases/latest/download/latest.json";

    /// Base64 of `untrusted comment: minisign public key:`. Every minisign
    /// public key file starts with this text.
    const MINISIGN_PUBKEY_PREFIX: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6";

    fn shipped_config() -> serde_json::Value {
        serde_json::from_str(TAURI_CONF).expect("tauri.conf.json parses as JSON")
    }

    #[test]
    fn updater_reads_manifest_from_the_latest_github_release() {
        let config = shipped_config();
        assert_eq!(
            config["plugins"]["updater"]["endpoints"],
            json!([MANIFEST_URL])
        );
    }

    #[test]
    fn updater_pubkey_is_a_minisign_public_key() {
        let config = shipped_config();
        let pubkey = config["plugins"]["updater"]["pubkey"]
            .as_str()
            .expect("updater pubkey is a string");
        assert!(
            pubkey.starts_with(MINISIGN_PUBKEY_PREFIX),
            "updater pubkey does not look like a minisign public key"
        );
    }

    #[test]
    fn bundles_include_updater_artifacts() {
        let config = shipped_config();
        assert_eq!(config["bundle"]["createUpdaterArtifacts"], json!(true));
    }

    #[test]
    fn ensure_expected_version_accepts_the_approved_release() {
        assert!(ensure_expected_version("1.1.0", "1.1.0").is_ok());
    }

    #[test]
    fn ensure_expected_version_rejects_a_newer_release_than_approved() {
        let err = ensure_expected_version("1.1.0", "1.2.0")
            .expect_err("a different release must not install");
        let message = err.to_string();
        assert!(message.contains("1.2.0"), "{message}");
        assert!(message.contains("1.1.0"), "{message}");
    }

    #[test]
    fn debug_builds_never_offer_in_place_updates() {
        assert!(!updates_supported());
    }

    #[test]
    fn update_info_serialises_with_the_field_names_the_frontend_reads() {
        let info = UpdateInfo {
            current_version: "1.0.0".to_string(),
            version: "1.1.0".to_string(),
        };
        assert_eq!(
            serde_json::to_value(&info).expect("UpdateInfo serialises"),
            json!({ "current_version": "1.0.0", "version": "1.1.0" })
        );
    }
}
