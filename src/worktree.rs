//! Task branches share the repository's object store. The user's checkout and
//! index stay untouched. An approved change is identified by its Git tree.

use anyhow::{Context, Result, ensure};
use std::{
    env, fs,
    io::Read,
    path::{Path, PathBuf},
    process::Command,
};

fn git(dir: &Path) -> Command {
    let mut cmd = Command::new("git");
    // Never inherit GIT_DIR, GIT_INDEX_FILE, config overrides or credentials.
    // Use a local identity for both commits and reflogs on clean machines.
    cmd.current_dir(dir)
        .env_clear()
        .envs(
            env::vars_os().filter(|(k, _)| {
                matches!(k.to_str(), Some("PATH" | "HOME" | "TMPDIR" | "SystemRoot"))
            }),
        )
        .env("LC_ALL", "C")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_LFS_SKIP_SMUDGE", "1")
        .env("GIT_AUTHOR_NAME", "Shiftkiln")
        .env("GIT_COMMITTER_NAME", "Shiftkiln")
        .env("GIT_AUTHOR_EMAIL", "shiftkiln@localhost")
        .env("GIT_COMMITTER_EMAIL", "shiftkiln@localhost")
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.sparseCheckout=false",
            "-c",
            "submodule.recurse=false",
            "-c",
            "maintenance.auto=false",
            "-c",
            "gc.auto=0",
        ]);
    cmd
}

fn output(cmd: &mut Command) -> Result<String> {
    let out = cmd.output().context("Could not run Git")?;
    ensure!(
        out.status.success(),
        "Git failed: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    let value = String::from_utf8(out.stdout).context("Git returned a non-UTF-8 path")?;
    Ok(value.strip_suffix('\n').unwrap_or(&value).to_owned())
}

fn read(dir: &Path, args: &[&str]) -> Result<String> {
    output(git(dir).args(args))
}

/// Claude has no shell. Send the exact checked tree against its immutable
/// base on stdin. An incomplete, binary or oversized patch stays with Codex.
pub(crate) fn review_diff(dir: &Path, base: &str, tree: &str) -> Result<Option<String>> {
    use std::process::Stdio;
    const MAX: u64 = 256 * 1024;
    oid(base)?;
    oid(tree)?;
    let mut child = git(dir)
        .args([
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--no-relative",
            "--ignore-submodules=none",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            base,
            tree,
            "--",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()
        .context("Missing Git output")?
        .take(MAX + 1)
        .read_to_end(&mut bytes);
    let success = child.wait()?.success();
    if read? as u64 > MAX {
        return Ok(None);
    }
    ensure!(success, "Could not read the checked diff for review");
    Ok(String::from_utf8(bytes).ok().filter(|s| {
        !s.trim().is_empty()
            && !s.contains('\0')
            && !s.lines().any(|line| line.starts_with("Binary files "))
    }))
}

fn oid(value: &str) -> Result<()> {
    ensure!(
        matches!(value.len(), 40 | 64) && value.bytes().all(|b| b.is_ascii_hexdigit()),
        "Expected a full Git object ID"
    );
    Ok(())
}

pub fn root(dir: &Path) -> Result<PathBuf> {
    let top =
        read(dir, &["rev-parse", "--show-toplevel"]).context("Choose a Git working directory")?;
    read(dir, &["rev-parse", "--verify", "HEAD^{commit}"])
        .context("Make an initial commit before queuing work")?;
    Ok(fs::canonicalize(top)?)
}

/// One local walk per project. Only positive matches are evidence. A squash,
/// missing ref or truncated history tells us nothing about personal acceptance.
pub(crate) fn recent_main(repo: &Path) -> std::collections::HashSet<String> {
    read(
        repo,
        &["rev-list", "--max-count=4096", "refs/heads/main", "--"],
    )
    .unwrap_or_default()
    .lines()
    .filter(|sha| oid(sha).is_ok())
    .map(str::to_owned)
    .collect()
}

pub fn source_commit(repo: &Path) -> Result<String> {
    let commit = read(repo, &["rev-parse", "--verify", "HEAD^{commit}"])?;
    oid(&commit)?;
    Ok(commit)
}

pub(crate) fn require_commit(repo: &Path, sha: &str) -> Result<()> {
    oid(sha)?;
    ensure!(
        read(
            repo,
            &["rev-parse", "--verify", &format!("{sha}^{{commit}}")]
        )? == sha,
        "Expected an exact local Git commit"
    );
    Ok(())
}

pub(crate) fn check_ancestors(repo: &Path, base: &str, commits: &[String]) -> Result<()> {
    require_commit(repo, base)?;
    for sha in commits {
        oid(sha)?;
        ensure!(
            git(repo)
                .args(["merge-base", "--is-ancestor", sha, base])
                .output()?
                .status
                .success(),
            "Combined commit must contain {sha}"
        );
    }
    Ok(())
}

pub(crate) fn base_tree(dir: &Path, sha: &str) -> Result<String> {
    oid(sha)?;
    read(dir, &["rev-parse", "--verify", &format!("{sha}^{{tree}}")])
}

fn reject_submodules(dir: &Path, rev: &str) -> Result<()> {
    let modes = read(dir, &["ls-tree", "-r", "--format=%(objectmode)", rev])?;
    ensure!(
        !modes.lines().any(|m| m == "160000"),
        "Submodules are unsupported"
    );
    Ok(())
}

fn task_branch(id: u64) -> String {
    format!("shiftkiln/task-{id}")
}

fn task_ref(id: u64) -> String {
    format!("refs/heads/{}", task_branch(id))
}

pub fn prepare(repo: &Path, dir: &Path, id: u64, base: Option<&str>) -> Result<String> {
    let repo = root(repo)?;
    let base = match base {
        Some(hash) => {
            require_commit(&repo, hash).context("Invalid base commit")?;
            hash.to_owned()
        }
        None => source_commit(&repo)?,
    };
    reject_submodules(&repo, &base)?;
    let branch = task_branch(id);
    let reference = task_ref(id);
    ensure!(
        read(&repo, &["for-each-ref", "--format=%(refname)", &reference])?.is_empty(),
        "Task branch {branch} already exists"
    );
    let parent = dir
        .parent()
        .context("Missing worktree parent")?
        .canonicalize()?;
    ensure!(
        !parent.starts_with(&repo),
        "Keep task worktrees outside the source checkout"
    );
    let dir = parent.join(dir.file_name().context("Missing worktree name")?);
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&dir).context("Task directory must be new")?;
    output(
        git(&repo)
            .args(["worktree", "add", "--quiet", "-b", &branch, "--"])
            .arg(&dir)
            .arg(&base),
    )?;
    check_base(&dir, id, &base)?;
    Ok(base)
}

fn head(dir: &Path, id: u64) -> Result<String> {
    let expected = task_ref(id);
    let gitdir = PathBuf::from(read(dir, &["rev-parse", "--absolute-git-dir"])?);
    let link =
        fs::read_to_string(gitdir.join("gitdir")).context("Expected a linked task worktree")?;
    let canonical = dir.canonicalize()?;
    ensure!(
        dir.symlink_metadata()?.is_dir()
            && gitdir.join(link.trim_end()).canonicalize()? == canonical.join(".git")
            && Path::new(&read(dir, &["rev-parse", "--show-toplevel"])?).canonicalize()?
                == canonical
            && read(dir, &["symbolic-ref", "--quiet", "HEAD"])? == expected,
        "Task directory or branch changed"
    );
    for marker in [
        "MERGE_HEAD",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "rebase-apply",
        "rebase-merge",
    ] {
        ensure!(
            !gitdir.join(marker).try_exists()?,
            "Finish the Git operation before continuing"
        );
    }
    ensure!(
        read(dir, &["ls-files", "--unmerged", "-z"])?.is_empty(),
        "Unresolved merge conflicts"
    );
    read(dir, &["rev-parse", "--verify", "HEAD^{commit}"])
}

pub fn check_base(dir: &Path, id: u64, base: &str) -> Result<()> {
    ensure!(head(dir, id)? == base, "Task base changed");
    Ok(())
}

const STATUS: &[&str] = &[
    "status",
    "--porcelain=v1",
    "-z",
    "--no-renames",
    "-uall",
    "--ignore-submodules=none",
];

// Catch common accidents before adding the file to the shared object store.
// Additional secret scanning belongs in the project's checks.
fn guard_files(dir: &Path) -> Result<()> {
    for row in read(dir, STATUS)?.split_terminator('\0') {
        let path = Path::new(row.get(3..).context("Malformed Git status")?);
        let file = dir.join(path);
        let meta = match file.symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue, // deletion
            other => other?,
        };
        let name = path
            .file_name()
            .context("Missing file name")?
            .to_string_lossy()
            .to_ascii_lowercase();
        ensure!(
            !matches!(
                name.as_str(),
                ".env" | ".netrc" | ".npmrc" | "id_rsa" | "id_dsa" | "id_ed25519" | "id_ecdsa"
            ) && !name.starts_with(".env.")
                && ![".pem", ".key", ".p12", ".pfx", ".keystore"]
                    .iter()
                    .any(|ext| name.ends_with(ext)),
            "Potential credential file: {}",
            path.display()
        );
        ensure!(!meta.is_dir(), "Nested repositories are unsupported");
        if meta.is_file() {
            let mut prefix = Vec::new();
            fs::File::open(file)?.take(8192).read_to_end(&mut prefix)?;
            ensure!(
                !String::from_utf8_lossy(&prefix).lines().any(|line| {
                    line.starts_with("-----BEGIN ") && line.ends_with("PRIVATE KEY-----")
                }),
                "Private key header in {}",
                path.display()
            );
        }
    }
    Ok(())
}

/// Only new or edited regular documentation qualifies. Compare immutable
/// objects, without rename detection, external diff programs or text filters.
pub(crate) fn change_risk(dir: &Path, base: &str, tree: &str) -> Result<crate::ChangeRisk> {
    use crate::ChangeRisk::{LargeDiff, OtherChange, SmallDocs, Unknown};
    oid(base)?;
    oid(tree)?;
    let diff = |format: &str| {
        read(
            dir,
            &[
                "diff-tree",
                "-r",
                "-z",
                "--no-commit-id",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                "--no-abbrev",
                format,
                base,
                tree,
                "--",
            ],
        )
    };
    let raw = diff("--raw")?;
    let mut entries = raw.split_terminator('\0');
    let mut files = 0;
    while let Some(header) = entries.next() {
        files += 1;
        if files > 4 {
            return Ok(LargeDiff);
        }
        let Some(path) = entries.next() else {
            return Ok(Unknown);
        };
        let doc = matches!(path, "README.md" | "README.txt")
            || path.strip_prefix("docs/").is_some_and(|p| {
                (p.ends_with(".md") || p.ends_with(".txt"))
                    && p.split('/').all(|part| {
                        !part.starts_with('.')
                            && !matches!(
                                part.to_ascii_lowercase().as_str(),
                                "agents.md"
                                    | "claude.md"
                                    | "skill.md"
                                    | "security.md"
                                    | "copilot-instructions.md"
                            )
                    })
            });
        let fields: Vec<_> = header.split_ascii_whitespace().collect();
        if !doc
            || !matches!(
                fields.as_slice(),
                [":000000", "100644", _, _, "A"] | [":100644", "100644", _, _, "M"]
            )
        {
            return Ok(OtherChange);
        }
        for blob in &fields[2..=3] {
            if blob.bytes().all(|b| b == b'0') {
                continue;
            }
            oid(blob)?;
            if read(dir, &["cat-file", "-s", blob])?.parse::<usize>()? > 16_384 {
                return Ok(LargeDiff);
            }
            if read(dir, &["cat-file", "blob", blob])?.contains('\0') {
                return Ok(OtherChange);
            }
        }
    }
    let stats = diff("--numstat")?;
    let mut lines = 0usize;
    let mut counted = 0;
    for file in stats.split_terminator('\0') {
        let mut row = file.splitn(3, '\t');
        for _ in 0..2 {
            let Some(n) = row.next().and_then(|s| s.parse::<usize>().ok()) else {
                return Ok(OtherChange);
            };
            lines = lines.saturating_add(n);
        }
        counted += 1;
    }
    Ok(if files == 0 || files != counted || lines == 0 {
        Unknown
    } else if lines > 80 {
        LargeDiff
    } else {
        SmallDocs
    })
}

pub fn snapshot(dir: &Path, id: u64, base: &str) -> Result<String> {
    check_base(dir, id, base)?;
    guard_files(dir)?;
    read(dir, &["add", "--all", "--", "."])?;
    let tree = read(dir, &["write-tree"])?;
    ensure!(
        tree != read(dir, &["rev-parse", "HEAD^{tree}"])?,
        "Task produced no changes"
    );
    reject_submodules(dir, &tree)?;
    verify(dir, id, base, &tree)?;
    Ok(tree)
}

pub fn verify(dir: &Path, id: u64, base: &str, tree: &str) -> Result<()> {
    check_base(dir, id, base)?;
    ensure!(
        read(dir, &["write-tree"])? == tree,
        "Staged changes differ from the approved tree"
    );
    // Rebuild the stat cache in a temporary index. This catches same-size edits
    // even when an agent has marked a path assume-unchanged in the real index.
    let tmp = tempfile::tempdir()?;
    let index = tmp.path().join("index");
    output(
        git(dir)
            .env("GIT_INDEX_FILE", &index)
            .args(["read-tree", tree]),
    )?;
    let status = output(git(dir).env("GIT_INDEX_FILE", &index).args(STATUS))?;
    ensure!(
        status
            .split_terminator('\0')
            .all(|row| row.as_bytes().get(1) == Some(&b' ')),
        "Working files changed after the snapshot"
    );
    Ok(())
}

pub fn finish(dir: &Path, id: u64, base: &str, tree: &str, title: &str) -> Result<String> {
    verify(dir, id, base, tree)?;
    let commit = read(dir, &["commit-tree", tree, "-p", base, "-m", title])?;
    // Compare-and-swap the named task ref. Never follow HEAD to another branch.
    let branch = task_ref(id);
    read(dir, &["update-ref", "--no-deref", &branch, &commit, base])?;
    Ok(commit)
}

/// Recover only a single, already committed child of the recorded base.
pub fn committed(dir: &Path, id: u64, base: &str, tree: &str) -> Result<Option<String>> {
    oid(base)?;
    oid(tree)?;
    let commit = head(dir, id)?;
    if commit == base {
        return Ok(None);
    }
    let actual = read(
        dir,
        &[
            "log",
            "-1",
            "--no-show-signature",
            "--format=%T %P",
            &commit,
        ],
    )?;
    ensure!(
        actual == format!("{tree} {base}"),
        "Unexpected commit on task branch"
    );
    // The tip may have moved while we inspected the commit. Recheck it
    // along with the current index and files before crediting this result.
    verify(dir, id, &commit, tree)?;
    Ok(Some(commit))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Result<(tempfile::TempDir, PathBuf, PathBuf)> {
        let home = tempfile::tempdir()?;
        let repo = home.path().join("source");
        let task = home.path().join("task files");
        fs::create_dir(&repo)?;
        read(&repo, &["init", "-q", "-b", "main"])?;
        ensure!(root(&repo).is_err(), "Unborn repositories must be refused");
        fs::write(repo.join("tracked"), "base")?;
        fs::write(repo.join(".gitignore"), "/build/\n")?;
        read(&repo, &["add", "--all"])?;
        read(&repo, &["commit", "-qm", "Initial"])?;
        Ok((home, repo, task))
    }

    #[test]
    fn commits_approved_tree_and_preserves_user_changes() -> Result<()> {
        let (_home, repo, dir) = fixture()?;
        fs::write(repo.join("tracked"), "user edit")?;
        read(&repo, &["add", "tracked"])?;
        let before = read(&repo, &["write-tree"])?;
        let base = prepare(&repo, &dir, 1, None)?;
        assert_eq!(fs::read_to_string(dir.join("tracked"))?, "base");
        assert!(snapshot(&dir, 1, &base).is_err());
        fs::write(dir.join("new\nfile"), "work")?;
        fs::remove_file(dir.join("tracked"))?;
        let tree = snapshot(&dir, 1, &base)?;
        fs::create_dir(dir.join("build"))?;
        fs::write(dir.join("build/ignored"), "artifact")?;
        assert_eq!(committed(&dir, 1, &base, &tree)?, None);
        let commit = finish(&dir, 1, &base, &tree, "Local task")?;
        assert_eq!(committed(&dir, 1, &base, &tree)?, Some(commit));
        assert!(committed(&dir, 1, &base, &before).is_err());
        assert!(finish(&dir, 1, &base, &tree, "Duplicate").is_err());
        assert_eq!(
            read(&dir, &["log", "-1", "--format=%ae %ce"])?,
            "shiftkiln@localhost shiftkiln@localhost"
        );
        assert_eq!(read(&dir, &["show", "HEAD:new\nfile"])?, "work");
        assert!(read(&dir, &["show", "HEAD:build/ignored"]).is_err());
        assert_eq!(read(&repo, &["write-tree"])?, before);
        assert_eq!(read(&repo, &["rev-parse", "HEAD"])?, base);
        assert_eq!(fs::read_to_string(repo.join("tracked"))?, "user edit");
        Ok(())
    }

    #[test]
    fn rejects_untracked_staged_hidden_and_branch_drift() -> Result<()> {
        let (_home, repo, dir) = fixture()?;
        let base = prepare(&repo, &dir, 2, None)?;
        fs::write(dir.join("tracked"), "good")?;
        let tree = snapshot(&dir, 2, &base)?;
        fs::write(dir.join("late"), "surprise")?;
        assert!(verify(&dir, 2, &base, &tree).is_err());
        fs::remove_file(dir.join("late"))?;
        read(&dir, &["update-index", "--assume-unchanged", "tracked"])?;
        fs::write(dir.join("tracked"), "evil")?;
        assert!(finish(&dir, 2, &base, &tree, "Drift").is_err());
        read(&dir, &["update-index", "--no-assume-unchanged", "tracked"])?;
        read(&dir, &["add", "tracked"])?;
        fs::write(dir.join("tracked"), "good")?;
        assert!(verify(&dir, 2, &base, &tree).is_err());
        read(&dir, &["add", "tracked"])?;
        verify(&dir, 2, &base, &tree)?;
        read(&dir, &["checkout", "--detach", "-q", "HEAD"])?;
        assert!(finish(&dir, 2, &base, &tree, "Wrong branch").is_err());
        assert_eq!(read(&repo, &["rev-parse", "shiftkiln/task-2"])?, base);
        Ok(())
    }

    #[test]
    fn refuses_recovery_for_an_approved_tree_with_extra_history() -> Result<()> {
        let (_home, repo, dir) = fixture()?;
        let base = prepare(&repo, &dir, 6, None)?;
        fs::write(dir.join("tracked"), "approved")?;
        let tree = snapshot(&dir, 6, &base)?;
        let first = finish(&dir, 6, &base, &tree, "Task")?;
        read(&dir, &["commit", "--allow-empty", "-qm", "Extra commit"])?;
        assert!(committed(&dir, 6, &base, &tree).is_err());
        assert!(check_base(&dir, 6, &first).is_err());
        Ok(())
    }

    #[test]
    fn recovery_requires_the_base_as_the_only_parent() -> Result<()> {
        let (_home, repo, dir) = fixture()?;
        let base = prepare(&repo, &dir, 8, None)?;
        fs::write(dir.join("tracked"), "approved")?;
        let tree = snapshot(&dir, 8, &base)?;
        let commit = finish(&dir, 8, &base, &tree, "Task")?;
        assert_eq!(committed(&dir, 8, &base, &tree)?.as_ref(), Some(&commit));

        // Same tree and expected first parent, but an extra parent.
        let merge = read(
            &dir,
            &[
                "commit-tree",
                &tree,
                "-p",
                &base,
                "-p",
                &commit,
                "-m",
                "Merge",
            ],
        )?;
        read(&dir, &["update-ref", "HEAD", &merge, &commit])?;
        verify(&dir, 8, &merge, &tree)?;
        assert!(committed(&dir, 8, &base, &tree).is_err());
        Ok(())
    }

    #[test]
    fn recovery_preserves_staged_drift_even_when_files_match() -> Result<()> {
        let (_home, repo, dir) = fixture()?;
        let base = prepare(&repo, &dir, 9, None)?;
        fs::write(dir.join("tracked"), "approved")?;
        let tree = snapshot(&dir, 9, &base)?;
        finish(&dir, 9, &base, &tree, "Task")?;
        fs::write(dir.join("tracked"), "later edit")?;
        read(&dir, &["add", "tracked"])?;
        fs::write(dir.join("tracked"), "approved")?;
        assert!(committed(&dir, 9, &base, &tree).is_err());
        assert_eq!(read(&dir, &["show", ":tracked"])?, "later edit");
        assert_eq!(fs::read_to_string(dir.join("tracked"))?, "approved");
        Ok(())
    }

    #[test]
    fn preserves_unmerged_index_entries_even_without_merge_head() -> Result<()> {
        let (_home, repo, dir) = fixture()?;
        let base = prepare(&repo, &dir, 7, None)?;
        let side = |value: &str| {
            fs::write(dir.join("tracked"), value)?;
            read(&dir, &["add", "tracked"])?;
            read(&dir, &["write-tree"])
        };
        let theirs = side("theirs")?;
        let ours = side("ours")?;
        read(&dir, &["read-tree", "-i", "-m", &base, &ours, &theirs])?;
        let before = read(&dir, &["ls-files", "-u"])?;
        assert!(!before.is_empty());
        assert!(snapshot(&dir, 7, &base).is_err());
        assert_eq!(read(&dir, &["ls-files", "-u"])?, before);
        Ok(())
    }

    #[test]
    fn refuses_unsafe_inputs_and_reuses_only_the_requested_commit() -> Result<()> {
        let (home, repo, dir) = fixture()?;
        fs::create_dir(&dir)?;
        assert!(prepare(&repo, &dir, 3, None).is_err());
        assert!(prepare(&repo, &repo.join("nested"), 3, None).is_err());
        let path = home.path().join("different");
        assert!(prepare(&repo, &path, 3, Some("HEAD")).is_err());
        let base = read(&repo, &["rev-parse", "HEAD"])?;
        read(&repo, &["commit", "--allow-empty", "-qm", "Later"])?;
        assert_eq!(prepare(&repo, &path, 3, Some(&base))?, base);
        assert!(prepare(&repo, &home.path().join("duplicate"), 3, None).is_err());
        check_base(&path, 3, &base)?;
        assert!(check_base(&path, 3, &read(&repo, &["rev-parse", "HEAD"])?).is_err());
        assert!(snapshot(&path, 4, &base).is_err());
        assert!(snapshot(&repo, 3, &base).is_err());
        Ok(())
    }

    #[test]
    fn blocks_credentials_merges_and_submodules() -> Result<()> {
        let (_home, repo, dir) = fixture()?;
        let base = prepare(&repo, &dir, 4, None)?;
        for (name, content) in [
            (".env.local", "value"),
            ("id_rsa", "value"),
            ("text", concat!("-----BEGIN OPENSSH ", "PRIVATE KEY-----")),
        ] {
            fs::write(dir.join(name), content)?;
            assert!(snapshot(&dir, 4, &base).is_err());
            fs::remove_file(dir.join(name))?;
        }
        assert!(read(&dir, &["diff", "--cached", "--name-only"])?.is_empty());
        let merge =
            PathBuf::from(read(&dir, &["rev-parse", "--absolute-git-dir"])?).join("MERGE_HEAD");
        fs::write(&merge, &base)?;
        fs::write(dir.join("tracked"), "new")?;
        assert!(snapshot(&dir, 4, &base).is_err());
        let link = format!("160000,{base},child");
        read(&repo, &["update-index", "--add", "--cacheinfo", &link])?;
        read(&repo, &["commit", "-qm", "Add gitlink"])?;
        assert!(prepare(&repo, &dir.with_file_name("next"), 5, None).is_err());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn repository_hooks_never_run() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let (_home, repo, dir) = fixture()?;
        for hook in ["post-checkout", "reference-transaction", "pre-commit"] {
            let path = repo.join(".git/hooks").join(hook);
            fs::write(&path, "#!/bin/sh\nexit 1\n")?;
            fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
        }
        let base = prepare(&repo, &dir, 5, None)?;
        fs::write(dir.join("tracked"), "change")?;
        let tree = snapshot(&dir, 5, &base)?;
        finish(&dir, 5, &base, &tree, "No hooks")?;
        Ok(())
    }
}
