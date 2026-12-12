use anyhow::{anyhow, ensure, Context, Result};
use reqwest::{blocking::Client, StatusCode};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use tauri::{AppHandle, Manager};
#[cfg(not(target_os = "android"))]
use tauri_plugin_opener::OpenerExt;
#[cfg(target_os = "android")]
use tauri_plugin_tv_python::TvPythonExt;

const REPOSITORY: &str = "Wgmlgz/frog";

fn installer_name() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("android", "aarch64") => Some("frog-android-arm64.apk"),
        ("windows", "x86_64") => Some("frog-windows-x64.exe"),
        ("linux", "x86_64") => Some("frog-linux-x64.AppImage"),
        ("macos", "x86_64") => Some("frog-macos-x64.dmg"),
        ("macos", "aarch64") => Some("frog-macos-arm64.dmg"),
        _ => None,
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum UpdateCheck {
    UpToDate,
    Available { version: String },
    Unsupported,
}

fn client() -> Result<Client> {
    Ok(Client::builder()
        .user_agent("Frog")
        .https_only(true)
        .connect_timeout(Duration::from_secs(10))
        .build()?)
}

fn latest(client: &Client, current: &Version) -> Result<Option<(Version, Asset)>> {
    let response = client
        .get(format!(
            "https://api.github.com/repos/{REPOSITORY}/releases/latest"
        ))
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(15))
        .send()
        .context("Could not check GitHub for updates")?;
    if response.status() == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let release: Release = serde_json::from_reader(response.error_for_status()?)?;
    let tag = release
        .tag_name
        .strip_prefix('v')
        .context("GitHub release has an invalid tag")?;
    let version = Version::parse(tag).context("GitHub release has an invalid version")?;
    if !version.pre.is_empty() || version.cmp_precedence(current).is_le() {
        return Ok(None);
    }
    let name = installer_name().context("Updates are unavailable on this platform")?;
    let asset = release
        .assets
        .into_iter()
        .find(|asset| asset.name == name && asset.size > 0)
        .context("The latest release has no installer for this platform")?;
    asset_hash(&asset)?;
    Ok(Some((version, asset)))
}

fn asset_hash(asset: &Asset) -> Result<&str> {
    asset
        .digest
        .as_deref()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .filter(|hash| hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .context("The update installer has no valid SHA-256 checksum")
}

#[tauri::command]
pub(crate) async fn check_app_update(app: AppHandle) -> Result<UpdateCheck, String> {
    if installer_name().is_none() {
        return Ok(UpdateCheck::Unsupported);
    }
    let current = app.package_info().version.clone();
    tauri::async_runtime::spawn_blocking(move || {
        Ok(match latest(&client()?, &current)? {
            Some((version, _)) => UpdateCheck::Available {
                version: version.to_string(),
            },
            None => UpdateCheck::UpToDate,
        })
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error: anyhow::Error| format!("{error:#}"))
}

fn download(app: &AppHandle, requested_version: &str) -> Result<PathBuf> {
    let client = client()?;
    let (version, asset) = latest(&client, &app.package_info().version)?
        .ok_or_else(|| anyhow!("No update is available. Check for updates again."))?;
    ensure!(
        version.to_string() == requested_version,
        "The latest version has changed. Check for updates again."
    );

    #[cfg(target_os = "android")]
    let (directory, filename) = (
        app.path().app_cache_dir()?.join("updates"),
        asset.name.clone(),
    );
    #[cfg(not(target_os = "android"))]
    let (directory, filename) = (
        app.path().download_dir()?.join("Frog Updates"),
        asset.name.replacen("frog-", &format!("frog-{version}-"), 1),
    );
    fs::create_dir_all(&directory)?;
    let destination = directory.join(filename);
    let expected_hash = asset_hash(&asset)?;
    if verified_file(&destination, asset.size, expected_hash) {
        return Ok(destination);
    }

    let url = format!(
        "https://github.com/{REPOSITORY}/releases/download/v{version}/{}",
        asset.name
    );
    let response = client
        .get(url)
        .timeout(Duration::from_secs(600))
        .send()?
        .error_for_status()?;
    let mut temporary = tempfile::NamedTempFile::new_in(&directory)?;
    // Cap the download at one byte beyond the published size to detect oversized responses.
    let bytes = std::io::copy(
        &mut response.take(asset.size.saturating_add(1)),
        &mut temporary,
    )?;
    temporary.flush()?;
    ensure!(
        bytes == asset.size && verified_file(temporary.path(), asset.size, expected_hash),
        "The downloaded installer failed verification. Please try again."
    );
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        temporary
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o700))?;
    }
    temporary.persist(&destination)?;
    Ok(destination)
}

fn verified_file(path: &Path, size: u64, hash: &str) -> bool {
    let verify = || -> Result<bool> {
        let mut file = fs::File::open(path)?;
        let mut digest = Sha256::new();
        Ok(file.metadata()?.len() == size
            && std::io::copy(&mut file, &mut digest)? == size
            && hex::encode(digest.finalize()).eq_ignore_ascii_case(hash))
    };
    verify().unwrap_or(false)
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DownloadStatus {
    #[cfg(not(target_os = "android"))]
    Downloaded,
    #[cfg(target_os = "android")]
    InstallerOpened,
    #[cfg(target_os = "android")]
    PermissionRequired,
}

#[tauri::command]
pub(crate) async fn download_app_update(
    app: AppHandle,
    version: String,
) -> Result<DownloadStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = download(&app, &version)?;
        #[cfg(target_os = "android")]
        {
            let _ = path;
            Ok(if app.tv_python().install_update()? {
                DownloadStatus::InstallerOpened
            } else {
                DownloadStatus::PermissionRequired
            })
        }
        #[cfg(not(target_os = "android"))]
        {
            app.opener()
                .reveal_item_in_dir(&path)
                .with_context(|| format!("Installer saved to {}", path.display()))?;
            Ok(DownloadStatus::Downloaded)
        }
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error: anyhow::Error| format!("{error:#}"))
}
