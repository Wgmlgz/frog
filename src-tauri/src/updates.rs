use anyhow::{anyhow, ensure, Context, Result};
use reqwest::{blocking::Client, StatusCode};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager};
#[cfg(not(target_os = "android"))]
use tauri_plugin_opener::OpenerExt;
#[cfg(target_os = "android")]
use tauri_plugin_tv_python::TvPythonExt;

const REPOSITORY: &str = "Wgmlgz/frog";
const MANIFEST_NAME: &str = "frog-update.json";
const CHECK_INTERVAL: u64 = 6 * 60 * 60;
const MIN_CHECK_INTERVAL: u64 = 60;
static RELEASE_CACHE_LOCK: Mutex<()> = Mutex::new(());

fn installer_name() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("android", "aarch64") => Some("frog-android-arm64.apk"),
        ("windows", "x86_64") => Some("frog-windows-x64.exe"),
        ("linux", "x86_64") => Some("frog-linux-x64.AppImage"),
        ("macos", "aarch64") => Some("frog-macos-arm64.dmg"),
        _ => None,
    }
}

#[derive(Deserialize, Serialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize, Serialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

#[derive(Default, Deserialize, Serialize)]
struct ReleaseCache {
    release: Option<Release>,
    checked_at: u64,
    retry_at: u64,
    error: Option<String>,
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

fn fetch_release(client: &Client, retry_at: &mut u64, now: u64) -> Result<Release> {
    let response = client
        .get(format!(
            "https://github.com/{REPOSITORY}/releases/latest/download/{MANIFEST_NAME}"
        ))
        .timeout(Duration::from_secs(15))
        .send()
        .context("Could not check GitHub for updates")?;
    let status = response.status();
    if matches!(
        status,
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS
    ) {
        let retry_after = response
            .headers()
            .get("retry-after")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(3600);
        *retry_at = now.saturating_add(retry_after.max(MIN_CHECK_INTERVAL));
        return Err(anyhow!(
            "GitHub is temporarily limiting update checks. Try again later."
        ));
    }
    ensure!(
        status != StatusCode::NOT_FOUND,
        "The latest Frog release has no update manifest yet."
    );
    let release: Release = serde_json::from_reader(response.error_for_status()?.take(64 * 1024))
        .context("Could not read the Frog update manifest")?;
    release_version(&release)?;
    Ok(release)
}

fn cached_release(app: &AppHandle, client: &Client, force: bool) -> Result<Release> {
    let _guard = RELEASE_CACHE_LOCK
        .lock()
        .map_err(|_| anyhow!("Could not lock the update cache"))?;
    let directory = app.path().app_cache_dir()?;
    let path = directory.join(MANIFEST_NAME);
    let mut cache: ReleaseCache = fs::File::open(&path)
        .ok()
        .and_then(|file| serde_json::from_reader(file).ok())
        .unwrap_or_default();
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let fresh = now
        .checked_sub(cache.checked_at)
        .is_some_and(|age| age < CHECK_INTERVAL);
    if !force && fresh {
        if let Some(release) = cache.release {
            return Ok(release);
        }
    }
    if now < cache.retry_at {
        if let Some(error) = cache.error {
            return Err(anyhow!(error));
        }
        if let Some(release) = cache.release {
            return Ok(release);
        }
    }

    cache.retry_at = now.saturating_add(MIN_CHECK_INTERVAL);
    match fetch_release(client, &mut cache.retry_at, now) {
        Ok(release) => {
            cache.release = Some(release);
            cache.checked_at = now;
            cache.error = None;
        }
        Err(error) => cache.error = Some(format!("{error:#}")),
    }
    // Cache failures as well so restarts and repeated clicks honor the cooldown.
    let _ = write_release_cache(&directory, &path, &cache);
    if let Some(error) = cache.error {
        return Err(anyhow!(error));
    }
    cache.release.context("The update manifest is unavailable")
}

fn write_release_cache(directory: &Path, path: &Path, cache: &ReleaseCache) -> Result<()> {
    fs::create_dir_all(directory)?;
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    serde_json::to_writer(&mut temporary, cache)?;
    temporary.flush()?;
    temporary.persist(path)?;
    Ok(())
}

fn release_version(release: &Release) -> Result<Version> {
    let tag = release
        .tag_name
        .strip_prefix('v')
        .context("The update manifest has an invalid tag")?;
    Version::parse(tag).context("The update manifest has an invalid version")
}

fn latest(release: Release, current: &Version) -> Result<Option<(Version, Asset)>> {
    let version = release_version(&release)?;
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
pub(crate) async fn check_app_update(
    app: AppHandle,
    force: Option<bool>,
) -> Result<UpdateCheck, String> {
    if installer_name().is_none() {
        return Ok(UpdateCheck::Unsupported);
    }
    let current = app.package_info().version.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let release = cached_release(&app, &client()?, force.unwrap_or(false))?;
        Ok(match latest(release, &current)? {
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
    let release = cached_release(app, &client, false)?;
    let (version, asset) = latest(release, &app.package_info().version)?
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_manifest_keeps_verified_installer_metadata() -> Result<()> {
        let Some(name) = installer_name() else {
            return Ok(());
        };
        let installer = b"installer";
        let hash = hex::encode(Sha256::digest(installer));
        let directory = tempfile::tempdir()?;
        let path = directory.path().join(MANIFEST_NAME);
        let cache = ReleaseCache {
            release: Some(serde_json::from_value(serde_json::json!({
                "tag_name": "v2.1.0",
                "assets": [{ "name": name, "size": installer.len(), "digest": format!("sha256:{hash}") }]
            }))?),
            checked_at: 100,
            retry_at: 160,
            error: None,
        };
        write_release_cache(directory.path(), &path, &cache)?;
        let round_trip: ReleaseCache = serde_json::from_reader(fs::File::open(path)?)?;
        assert_eq!(round_trip.checked_at, 100);
        assert_eq!(round_trip.retry_at, 160);
        let (version, asset) =
            latest(round_trip.release.unwrap(), &Version::new(2, 0, 0))?.unwrap();
        assert_eq!(version, Version::new(2, 1, 0));
        let installer_path = directory.path().join(name);
        fs::write(&installer_path, installer)?;
        assert!(verified_file(
            &installer_path,
            asset.size,
            asset_hash(&asset)?
        ));
        fs::write(&installer_path, b"corrupted")?;
        assert!(!verified_file(
            &installer_path,
            asset.size,
            asset_hash(&asset)?
        ));
        Ok(())
    }
}
