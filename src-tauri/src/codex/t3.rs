use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
};
use tempfile::NamedTempFile;

const MANIFEST: &str = ".frog-t3-v1.json";
static LOCK: Mutex<()> = Mutex::new(());

#[derive(Deserialize)]
struct Registry {
    schema_version: u32,
    accounts: Vec<Account>,
}

#[derive(Deserialize)]
struct Account {
    account_key: String,
    email: Option<String>,
    alias: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    name: String,
    folder: String,
    added: bool,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Setup {
    config: PathBuf,
    root: PathBuf,
    accounts: Vec<Entry>,
    removed: Vec<String>,
}

fn home() -> Result<PathBuf, String> {
    std::env::home_dir().ok_or_else(|| "Cannot find your home directory".into())
}

fn private_dir(path: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)?;
    Ok(())
}

fn directory_exists(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(meta) => {
            ensure!(
                meta.is_dir(),
                "Expected a directory, not a link or file at {}",
                path.display()
            );
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn previous(root: &Path) -> Result<Option<Setup>> {
    if !directory_exists(root)? {
        return Ok(None);
    }
    let path = root.join(MANIFEST);
    if !path.try_exists()? {
        return Ok(None);
    }
    ensure!(
        path.symlink_metadata()?.is_file(),
        "Invalid T3 export manifest"
    );
    let setup: Setup = serde_json::from_slice(&fs::read(path)?)?;
    for entry in &setup.accounts {
        ensure!(
            entry.folder.starts_with("codex-")
                && entry
                    .folder
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_@.".contains(&c)),
            "Invalid account directory in T3 export manifest"
        );
    }
    Ok(Some(setup))
}

fn cli(args: &[String], path: Option<String>) -> Result<String> {
    let result = super::execute_codex_auth(args, path).map_err(anyhow::Error::msg)?;
    ensure!(
        result.ok,
        "codex-auth {} failed. Check your CLI and account settings.",
        args[0]
    );
    Ok(result.stdout)
}

fn rebuild(home: &Path, cli_path: Option<String>) -> Result<Setup> {
    let list = cli(
        &["list".into(), "--skip-api".into(), "--json".into()],
        cli_path.clone(),
    )?;
    let registry: Registry = serde_json::from_str(&list)?;
    ensure!(
        registry.schema_version == 1 && !registry.accounts.is_empty(),
        "Expected a nonempty codex-auth account list (schema 1)"
    );
    let stage = tempfile::Builder::new()
        .prefix(".frog-t3-")
        .tempdir_in(home)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(stage.path(), fs::Permissions::from_mode(0o700))?;
    }
    let source = stage.path().join("export");
    cli(
        &["export".into(), source.to_string_lossy().into_owned()],
        cli_path,
    )?;
    install(home, registry.accounts, &source)
}

fn install(home: &Path, accounts: Vec<Account>, source: &Path) -> Result<Setup> {
    let root = home.join(".codex-accounts");
    let old = previous(&root)?.map(|s| s.accounts).unwrap_or_default();
    if !directory_exists(&root)? {
        private_dir(&root)?;
    }
    let mut setup = Setup {
        config: home.join(".codex"),
        root: root.clone(),
        accounts: vec![],
        removed: vec![],
    };
    let mut updates = Vec::new();
    for account in accounts {
        // codex-auth's native export names snapshots by their base64url registry key.
        let key = URL_SAFE_NO_PAD.encode(&account.account_key);
        let file = source.join(format!("{key}.auth.json"));
        let bytes = fs::read(file)
            .context("Missing account snapshot. Check your codex-auth version and retry")?;
        let auth: serde_json::Value = serde_json::from_slice(&bytes)?;
        ensure!(
            auth.pointer("/tokens/access_token")
                .and_then(|v| v.as_str())
                .is_some_and(|v| !v.is_empty()),
            "Expected a Codex subscription login for every account"
        );
        let id = hex::encode(&Sha256::digest(account.account_key.as_bytes())[..6]);
        let email = account
            .email
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| id.clone());
        let slug: String = email
            .chars()
            .take(80)
            .map(|c| {
                if c.is_ascii_alphanumeric() || "-_@.".contains(c) {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let folder = format!("codex-{slug}-{id}");
        let added = !old.iter().any(|e| e.folder == folder);
        let dir = root.join(&folder);
        let exists = directory_exists(&dir)?;
        ensure!(
            !exists || !added || !dir.join("auth.json").try_exists()?,
            "Refusing to overwrite unmanaged credentials in {}",
            dir.display()
        );
        let mut temp = NamedTempFile::new_in(&root)?;
        temp.write_all(&bytes)?;
        updates.push((dir.join("auth.json"), Some(temp)));
        let label = account.alias.filter(|s| !s.is_empty()).unwrap_or(email);
        setup.accounts.push(Entry {
            name: format!("Codex · {label}"),
            folder,
            added,
        });
    }
    for entry in old {
        if !setup.accounts.iter().any(|e| e.folder == entry.folder) {
            let dir = root.join(entry.folder);
            if directory_exists(&dir)? {
                updates.push((dir.join("auth.json"), None));
            }
            setup.removed.push(entry.name);
        }
    }
    let mut manifest = NamedTempFile::new_in(&root)?;
    serde_json::to_writer(&mut manifest, &setup)?;
    updates.push((root.join(MANIFEST), Some(manifest)));
    commit(&root, updates)?;
    Ok(setup)
}

// T3 adds links to shared data inside each account directory. Only replace
// auth.json and the manifest, never traverse or recursively delete those links.
fn commit(root: &Path, updates: Vec<(PathBuf, Option<NamedTempFile>)>) -> Result<()> {
    let backup = tempfile::tempdir_in(root)?;
    let mut undo = Vec::new();
    let result = (|| -> Result<()> {
        for (index, (path, temp)) in updates.into_iter().enumerate() {
            let dir = path.parent().unwrap();
            if !directory_exists(dir)? {
                private_dir(dir)?;
            }
            let saved = backup.path().join(index.to_string());
            let existed = match path.symlink_metadata() {
                Ok(meta) => {
                    ensure!(
                        meta.is_file(),
                        "Expected a regular file at {}",
                        path.display()
                    );
                    fs::rename(&path, &saved)?;
                    true
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
                Err(e) => return Err(e.into()),
            };
            undo.push((path.clone(), existed.then_some(saved)));
            if let Some(file) = temp {
                file.persist(&path)?;
            }
        }
        Ok(())
    })();
    if let Err(error) = result {
        let mut failed = false;
        for (path, saved) in undo.into_iter().rev() {
            if let Some(saved) = saved {
                failed |= fs::rename(saved, path).is_err();
            } else if path.exists() {
                failed |= fs::remove_file(path).is_err();
            }
        }
        ensure!(
            !failed,
            "Could not restore all previous credentials. Recovery files are in {}",
            backup.keep().display()
        );
        return Err(error);
    }
    for (path, _) in undo {
        if !path.exists() {
            let _ = fs::remove_dir(path.parent().unwrap());
        }
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn codex_t3_export(cli_path: Option<String>) -> Result<Setup, String> {
    super::run_blocking(move || {
        let _guard = LOCK.lock().map_err(|_| "Export lock unavailable")?;
        rebuild(&home()?, cli_path).map_err(|e| format!("T3 export failed. {e:#}"))
    })
    .await
}

#[tauri::command]
pub(crate) fn codex_t3_setup() -> Result<Option<Setup>, String> {
    previous(&home()?.join(".codex-accounts")).map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) fn codex_t3_open(folder: bool) -> Result<(), String> {
    if folder {
        tauri_plugin_opener::open_path(home()?.join(".codex-accounts"), None::<&str>)
    } else {
        tauri_plugin_opener::open_url("t3code://", None::<&str>)
    }
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn snapshot(path: &Path, key: &str, token: &str) -> Account {
        let name = format!("{}.auth.json", URL_SAFE_NO_PAD.encode(key));
        fs::write(
            path.join(name),
            serde_json::json!({"tokens":{"access_token":token}}).to_string(),
        )
        .unwrap();
        Account {
            account_key: key.into(),
            email: Some("same@example.com".into()),
            alias: None,
        }
    }

    #[test]
    fn rebuild_tracks_changes_and_preserves_shared_data() {
        let temp = tempfile::tempdir().unwrap();
        let p = temp.path();
        let first = install(
            p,
            vec![snapshot(p, "one", "secret"), snapshot(p, "two", "secret")],
            p,
        )
        .unwrap();
        assert!(first.accounts.iter().all(|e| e.added));
        let one = first.root.join(&first.accounts[0].folder);
        let two = first.root.join(&first.accounts[1].folder);
        assert_ne!(one, two);
        fs::write(two.join("shared"), "keep").unwrap();
        let next = install(
            p,
            vec![snapshot(p, "one", "changed"), snapshot(p, "three", "new")],
            p,
        )
        .unwrap();
        assert!(!next.accounts[0].added && next.accounts[1].added);
        assert_eq!(next.removed.len(), 1);
        assert!(fs::read_to_string(one.join("auth.json"))
            .unwrap()
            .contains("changed"));
        assert!(!two.join("auth.json").exists());
        assert_eq!(fs::read_to_string(two.join("shared")).unwrap(), "keep");
        let saved = previous(&first.root).unwrap().unwrap();
        assert!(!serde_json::to_string(&saved).unwrap().contains("changed"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                one.join("auth.json")
                    .metadata()
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn invalid_destination_rolls_back_prior_writes() {
        let temp = tempfile::tempdir().unwrap();
        let p = temp.path();
        let first = install(
            p,
            vec![
                snapshot(p, "one", "original"),
                snapshot(p, "two", "original"),
            ],
            p,
        )
        .unwrap();
        let bad = first.root.join(&first.accounts[1].folder).join("auth.json");
        fs::remove_file(&bad).unwrap();
        fs::create_dir(&bad).unwrap();
        assert!(install(
            p,
            vec![snapshot(p, "one", "changed"), snapshot(p, "two", "changed")],
            p
        )
        .is_err());
        assert!(
            fs::read_to_string(first.root.join(&first.accounts[0].folder).join("auth.json"))
                .unwrap()
                .contains("original")
        );
        assert!(bad.is_dir());
    }
}
