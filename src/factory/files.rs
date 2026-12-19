//! Only regular, bounded UTF-8 documents. All references resolve in the
//! captured map, never via an authored path on the host.
use anyhow::{Context, Result, ensure};
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::Path,
};

pub(super) type Files = BTreeMap<String, String>;
const FILE_LIMIT: u64 = 32 * 1024;

pub(super) fn slug(value: &str) -> Result<()> {
    ensure!(
        (1..=64).contains(&value.len())
            && value.starts_with(|c: char| c.is_ascii_alphanumeric())
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)),
        "Use 1–64 letters, numbers, dots, hyphens or underscores starting with a letter or number"
    );
    Ok(())
}

pub(super) fn yaml<T: DeserializeOwned>(input: &str) -> Result<T> {
    let options = serde_saphyr::options! {
        with_snippet: false,
        reject_unsupported_tags: true,
        merge_keys: serde_saphyr::MergeKeyPolicy::Error,
        budget: serde_saphyr::budget! {
            max_events: 8192,
            max_depth: 32,
        },
    };
    // Decode native scalars before the typed schema. Numbers, booleans and
    // null must not be coerced into names or prompt strings.
    let doc: serde_json::Value = serde_saphyr::from_str_with_options(input, options)?;
    ensure!(doc.is_object(), "Expected one YAML mapping");
    Ok(serde_json::from_value(doc)?)
}

pub(super) fn markdown<T: DeserializeOwned>(text: &str) -> Result<(T, &str)> {
    let rest = text
        .strip_prefix("---\n")
        .context("Start Markdown with --- and YAML frontmatter")?;
    let (front, body) = rest
        .split_once("\n---\n")
        .context("Missing closing --- or Markdown body")?;
    ensure!(!body.trim().is_empty(), "Empty Markdown instructions");
    Ok((yaml(front)?, body.trim()))
}

pub(super) fn load(dir: &Path) -> Result<Files> {
    fn visit(
        root: &Path,
        relative: &str,
        files: &mut Files,
        entries: &mut usize,
        bytes: &mut usize,
    ) -> Result<()> {
        ensure!(
            relative.matches('/').count() <= 5,
            "Too many directory levels"
        );
        // Appending an empty path or a trailing slash makes lstat follow
        // a directory symlink on Unix. Keep the final component intact.
        let mut folder = root.to_path_buf();
        if !relative.is_empty() {
            folder.push(relative.trim_end_matches('/'));
        }
        ensure!(
            folder.symlink_metadata()?.is_dir(),
            "Choose a directory without symbolic links"
        );
        for entry in fs::read_dir(&folder)? {
            let entry = entry?;
            *entries += 1;
            ensure!(*entries <= 256, "Factory has more than 256 entries");
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!("Invalid filename"))?;
            slug(&name).with_context(|| format!("Unsupported factory filename {name}"))?;
            let key = format!("{relative}{name}");
            let kind = entry.file_type()?;
            if kind.is_dir() {
                visit(root, &format!("{key}/"), files, entries, bytes)?;
            } else {
                ensure!(kind.is_file(), "Expected a regular file at {key}");
                let file = File::options()
                    .read(true)
                    .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                    .open(entry.path())?;
                ensure!(
                    file.metadata()?.is_file(),
                    "Expected a regular file at {key}"
                );
                let mut data = String::new();
                file.take(FILE_LIMIT + 1).read_to_string(&mut data)?;
                *bytes += data.len();
                ensure!(
                    data.len() <= FILE_LIMIT as usize && *bytes <= 256 * 1024,
                    "Limit factory files to 32 KiB each and 256 KiB total"
                );
                ensure!(
                    !data
                        .chars()
                        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')),
                    "Control characters in {key}"
                );
                files.insert(key, data.replace("\r\n", "\n").replace('\r', "\n"));
            }
        }
        Ok(())
    }
    let mut files = Files::new();
    let root: std::path::PathBuf = dir.components().collect();
    visit(&root, "", &mut files, &mut 0, &mut 0)
        .with_context(|| format!("Cannot load factory directory {}", dir.display()))?;
    Ok(files)
}

pub(super) fn fingerprint(files: &Files) -> String {
    let mut hash = Sha256::new();
    for (key, value) in files {
        hash.update(key);
        hash.update([0]);
        hash.update(value);
        hash.update([0]);
    }
    use std::fmt::Write;
    let mut hex = String::with_capacity(64);
    for byte in hash.finalize() {
        write!(hex, "{byte:02x}").unwrap();
    }
    hex
}

pub(super) fn write_new(files: &Files, dir: &Path) -> Result<()> {
    for name in files.keys() {
        for part in name.split('/') {
            slug(part)?;
        }
    }
    fs::DirBuilder::new()
        .mode(0o700)
        .create(dir)
        .context("Choose a new directory for the factory. Existing files are never replaced.")?;
    for (name, text) in files {
        let path = dir.join(name);
        let mut parent = dir.to_owned();
        for part in name.split('/').take(name.matches('/').count()) {
            parent.push(part);
            if !parent.try_exists()? {
                fs::DirBuilder::new().mode(0o700).create(&parent)?;
            }
            ensure!(
                parent.symlink_metadata()?.is_dir(),
                "Unexpected link in destination"
            );
        }
        File::options()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)?
            .write_all(text.as_bytes())?;
    }
    Ok(())
}
