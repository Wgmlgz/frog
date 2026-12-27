use std::{
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
};

pub(super) fn unpack(path: &Path) -> anyhow::Result<(tempfile::TempDir, PathBuf)> {
    let file = File::open(path)?;
    anyhow::ensure!(file.metadata()?.len() <= 64 << 20, "ZIP exceeds 64 MiB");
    let mut archive = zip::ZipArchive::new(file)?;
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    let dir = builder.tempdir()?;
    let mut budget = 64u64 << 20;
    let mut count = 0;
    for i in 0..archive.len() {
        let entry = archive.by_index(i)?;
        let Some(name) = entry.enclosed_name() else {
            continue;
        };
        if !entry.is_file()
            || !name
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
            || name.components().any(|c| c.as_os_str() == "__MACOSX")
            || name
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("._"))
        {
            continue;
        }
        anyhow::ensure!(count < 4096, "ZIP contains more than 4096 JSON files");
        // Never use archive paths on disk. Different folders may each contain auth.json.
        let mut output = File::create_new(dir.path().join(format!("{count}.json")))?;
        let size = io::copy(&mut entry.take(budget + 1), &mut output)?;
        anyhow::ensure!(size <= budget, "Unpacked JSON exceeds 64 MiB");
        budget -= size;
        count += 1;
    }
    let target = match count {
        0 => anyhow::bail!("No JSON files found in ZIP"),
        1 => dir.path().join("0.json"),
        _ => dir.path().to_owned(),
    };
    Ok((dir, target))
}

pub(super) fn export_directory(output: &str) -> Option<&str> {
    output.lines().find_map(|line| {
        let (count, rest) = line.trim().strip_prefix("Exported ")?.split_once(' ')?;
        count.parse::<usize>().ok()?;
        rest.strip_prefix("accounts to ")
            .or_else(|| rest.strip_prefix("account to "))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn fixture(names: &[&str]) -> tempfile::NamedTempFile {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        let mut zip = zip::ZipWriter::new(file.as_file_mut());
        for name in names {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"{}").unwrap();
        }
        zip.finish().unwrap();
        file
    }

    #[test]
    fn nested_accounts_are_flattened_and_cleaned_up() {
        let zip = fixture(&[
            "one/auth.json",
            "two/sub/auth.json",
            "readme",
            "../bad.json",
            "__MACOSX/._auth.json",
        ]);
        let (dir, target) = unpack(zip.path()).unwrap();
        assert_eq!(target.read_dir().unwrap().count(), 2);
        assert_eq!(std::fs::read(target.join("1.json")).unwrap(), b"{}");
        drop(dir);
        assert!(!target.exists());
    }

    #[test]
    fn single_account_supports_alias_and_empty_archive_fails() {
        let (_dir, target) = unpack(fixture(&["sub/auth.JSON"]).path()).unwrap();
        assert!(target.is_file());
        assert!(unpack(fixture(&["notes.txt"]).path()).is_err());
    }

    #[test]
    fn export_paths_preserve_spaces() {
        assert_eq!(
            export_directory("Exported 2 accounts to /Users/My Files/backup\n"),
            Some("/Users/My Files/backup")
        );
        assert_eq!(
            export_directory("Exported 1 account to C:\\My Files\\backup\r\n"),
            Some(r"C:\My Files\backup")
        );
    }
}
