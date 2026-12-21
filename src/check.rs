//! A check is a trusted local program. The worker owns its deadline and evidence.
use anyhow::{Context, Result, bail, ensure};
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::{
    fs::{MetadataExt, PermissionsExt},
    process::CommandExt,
};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const LOG_LIMIT: usize = 128 * 1024;
const TAIL_LIMIT: usize = 2048;
const HINT_LIMIT: u64 = 1024;
// EX_TEMPFAIL is reserved for trusted checks that could not finish.
pub(crate) const TEMPORARY_FAILURE: i32 = 75;

#[derive(Debug)]
pub struct Outcome {
    pub exit: i32,
    pub hint: Option<String>,
    pub tail: String,
    pub proof: Option<String>,
    pub files: usize,
}

// Checks may leave a small local demonstration alongside the log. We never
// interpret the contents, follow links, or pass these files to a provider.
fn evidence(dir: Option<tempfile::TempDir>) -> (Option<String>, usize) {
    let Some(dir) = dir else { return (None, 0) };
    if dir.path().is_symlink() {
        return (None, 0);
    }
    let mut count = 0;
    if let Ok(files) = dir.path().read_dir() {
        for file in files.take(17) {
            let Ok(file) = file else { return (None, 0) };
            if count == 16
                || !file.file_type().is_ok_and(|f| f.is_file())
                || !file
                    .metadata()
                    .is_ok_and(|m| m.nlink() == 1 && m.len() <= 12 * 1024 * 1024)
                || !matches!(
                    file.path().extension().and_then(|e| e.to_str()),
                    Some("png" | "jpg" | "jpeg" | "mp4" | "mov" | "json" | "txt")
                )
            {
                return (None, 0);
            }
            count += 1;
        }
    }
    if count == 0 {
        return (None, 0);
    }
    let name = dir
        .keep()
        .file_name()
        .map(|s| s.to_string_lossy().into_owned());
    (name, count)
}

fn arguments(command: &str) -> Result<Vec<String>> {
    ensure!(!command.contains('\0'), "command contains a NUL byte");
    // Check the original input so a quoted literal such as 'a&b' stays valid.
    let mut quote = None;
    let mut chars = command.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' && quote != Some('\'') {
            chars.next();
        } else if quote == Some(ch) {
            quote = None;
        } else if quote.is_none() {
            match ch {
                '\'' | '"' => quote = Some(ch),
                ';' | '&' | '|' | '<' | '>' | '`' | '(' | ')' | '\n' | '\r' => {
                    bail!("use a single command, or put shell steps in a trusted script")
                }
                _ => {}
            }
        }
    }
    let args = shlex::split(command).context("unclosed quote or trailing backslash in command")?;
    ensure!(
        args.first().is_some_and(|arg| !arg.trim().is_empty()),
        "command needs an executable"
    );
    Ok(args)
}

// Check absolute host paths at registration. Resolve bare names using the
// worker's actual PATH before paying for an implementation. Relative scripts
// may be created by the task itself, so leave those to the normal check.
pub fn checked_args(command: &str, worktree: Option<&Path>) -> Result<Vec<String>> {
    let args = arguments(command)?;
    let name = &args[0];
    let path = Path::new(name);
    let executable = |p: &Path| {
        p.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if path.is_absolute() {
        ensure!(
            executable(path),
            "Program {name} is missing or not executable. Check its path and permissions."
        );
    } else if !name.contains('/')
        && let Some(dir) = worktree
        && let Some(search) = std::env::var_os("PATH")
    {
        ensure!(
            std::env::split_paths(&search).any(|p| executable(&dir.join(p).join(name))),
            "Check program {name} is unavailable on the worker's PATH. Install it or fix PATH, then retry."
        );
    }
    Ok(args)
}

// Read only the original file descriptor. A replaced path, truncated UTF-8
// string, terminal control sequence or oversize hint must never become feedback.
fn read_hint(file: &tempfile::NamedTempFile) -> Option<String> {
    let mut hint = String::new();
    file.as_file()
        .take(HINT_LIMIT + 1)
        .read_to_string(&mut hint)
        .ok()?;
    if hint.len() > HINT_LIMIT as usize
        || hint
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return None;
    }
    let hint = hint.trim();
    (!hint.is_empty()).then(|| hint.to_string())
}

#[cfg(test)]
fn run(
    worktree: &Path,
    command: &str,
    log: &Path,
    timeout: Duration,
    share_hints: bool,
) -> Result<Outcome> {
    run_local(worktree, command, log, timeout, share_hints, None, None)
}

pub(crate) fn run_local(
    worktree: &Path,
    command: &str,
    log: &Path,
    timeout: Duration,
    share_hints: bool,
    trial: Option<(&crate::Trial, &AtomicBool)>,
    task: Option<&crate::Task>,
) -> Result<Outcome> {
    let kind = if trial.is_some() {
        "Try command"
    } else {
        "check"
    };
    let args = arguments(command)?;
    ensure!(!timeout.is_zero(), "{kind} timeout must be positive");
    let folder = log.parent().context("missing log folder")?;
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    let proof = trial
        .is_none()
        .then(|| tempfile::Builder::new().prefix("proof-").tempdir_in(folder))
        .transpose()?;
    let hint = share_hints
        .then(|| tempfile::NamedTempFile::new_in(folder))
        .transpose()?;
    let (mut input, output) = io::pipe()?;
    // SAFETY: input owns the fresh read descriptor for this entire call.
    if unsafe { libc::fcntl(input.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) } == -1 {
        return Err(io::Error::last_os_error().into());
    }
    let env = [
        "PATH",
        "HOME",
        "LANG",
        "LC_ALL",
        "LC_CTYPE",
        "TMPDIR",
        "CARGO_HOME",
        "RUSTUP_HOME",
        "RUSTUP_TOOLCHAIN",
        "CARGO_TARGET_DIR",
        "DEVELOPER_DIR",
        "SDKROOT",
        "MACOSX_DEPLOYMENT_TARGET",
    ];
    let start = Instant::now();
    let mut cmd = if trial.is_some() {
        crate::launch::program(&args[0])
    } else {
        Command::new(&args[0])
    };
    cmd.args(&args[1..])
        .current_dir(worktree)
        .env_clear()
        .envs(
            env.into_iter()
                .filter_map(|k| std::env::var_os(k).map(|v| (k, v))),
        )
        .env("TERM", "dumb")
        .env("NO_COLOR", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(output.try_clone()?)
        .stderr(output)
        .process_group(0);
    if let Some(t) = task {
        let v = &t.verification;
        if v.tree == t.tree && v.attempt == t.attempts && !t.tree.is_empty() {
            if let Some(ms) = v.implementation_ms {
                cmd.env("SHIFTKILN_IMPLEMENTATION_MS", ms.to_string());
            }
            if t.phase == crate::Phase::Check && v.quick_ms.is_some() {
                cmd.env("SHIFTKILN_QUICK_PASSED", "1");
            }
        }
    }
    if let Some(b) = task.and_then(|t| t.benchmark.as_ref()) {
        cmd.env("SHIFTKILN_BENCHMARK_SUITE", &b.suite)
            .env("SHIFTKILN_BENCHMARK_CASE", &b.case)
            .env("SHIFTKILN_BENCHMARK_VARIANT", &b.variant);
    }
    if let Some(file) = &hint {
        cmd.env("SHIFTKILN_HINT_FILE", file.path());
    }
    if let Some(dir) = &proof {
        cmd.env("SHIFTKILN_PROOF_DIR", dir.path()).env(
            "SHIFTKILN_CHECK_DEADLINE_AT",
            (crate::now() + timeout.as_secs() as i64).to_string(),
        );
    }
    if let Some((trial, stop)) = trial {
        ensure!(!stop.load(Ordering::Relaxed), "Try stopped");
        cmd.env("SHIFTKILN_COMMIT", &trial.commit)
            .env("SHIFTKILN_TASK_ID", trial.id.to_string())
            .env("SHIFTKILN_TRY_DIR", &trial.output);
    }
    let mut child = cmd
        .spawn()
        .with_context(|| format!("could not start {kind} {}", args[0]))?;

    drop(cmd);
    let mut bytes = VecDeque::with_capacity(LOG_LIMIT);
    let mut pump = || -> io::Result<bool> {
        let mut block = [0; 16 * 1024];
        match input.read(&mut block) {
            Ok(n) => {
                bytes.drain(..(bytes.len() + n).saturating_sub(LOG_LIMIT));
                bytes.extend(&block[..n]);
                Ok(n > 0)
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) =>
            {
                Ok(false)
            }
            Err(e) => Err(e),
        }
    };
    let result = (|| -> Result<_> {
        loop {
            if let Some(status) = child.try_wait()? {
                return Ok(status);
            }
            if let Some((_, stop)) = trial {
                ensure!(!stop.load(Ordering::Relaxed), "Try stopped");
            }
            ensure!(
                start.elapsed() < timeout,
                "{kind} timed out after {timeout:?}"
            );
            if !pump()? {
                std::thread::sleep(Duration::from_millis(if trial.is_some() { 40 } else { 10 }));
            }
        }
    })();
    if result.is_err() {
        // SAFETY: the unreaped child is the leader of our dedicated process group.
        unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
        child.wait()?;
    }
    // Collect buffered output without waiting for inherited writers to close.
    for _ in 0..64 {
        if !pump()? {
            break;
        }
    }
    let data = bytes.make_contiguous();
    file.write_all(data)?;
    file.persist(log)?;
    let status = result?;
    let exit = status
        .code()
        .with_context(|| format!("{kind} stopped by {status}. Inspect the log and retry."))?;
    let summary = String::from_utf8_lossy(&data[data.len().saturating_sub(TAIL_LIMIT)..]);
    let tail: String = summary
        .trim()
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect();
    let (proof, files) = evidence(proof);
    Ok(Outcome {
        proof,
        files,
        exit,
        hint: if exit == 0 {
            None
        } else {
            hint.as_ref().and_then(read_hint)
        },
        // A silent exit has no diagnostic to match across attempts.
        tail: tail[tail.ceil_char_boundary(tail.len().saturating_sub(TAIL_LIMIT))..].to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn rejects_chains_and_bad_quoting_without_reinterpreting_literals() {
        for cmd in [
            "",
            "''",
            "bad\0arg",
            "echo 'oops",
            "a&&b",
            "a | b",
            "a;b",
            "a\nb",
            "a > b",
            "a $(b)",
        ] {
            assert!(checked_args(cmd, None).is_err(), "{cmd:?}");
        }
        assert_eq!(
            arguments(r#""a b" 'x & y' z\;z"#).unwrap(),
            ["a b", "x & y", "z;z"]
        );
    }

    #[test]
    fn missing_program_is_an_infrastructure_error() {
        let dir = tempfile::tempdir().unwrap();
        let err = run(
            dir.path(),
            "./missing",
            &dir.path().join("log"),
            Duration::from_secs(1),
            false,
        )
        .unwrap_err();
        assert!(err.to_string().contains("could not start check"));
    }

    #[test]
    fn excludes_unrelated_environment_and_does_not_wait_for_inherited_writers() {
        let dir = tempfile::tempdir().unwrap();
        let cmd = r#"/bin/sh -c 'test -z "$CARGO_PKG_VERSION" || exit 1; (sleep 1; echo late) & echo ready'"#;
        let out = run(
            dir.path(),
            cmd,
            &dir.path().join("log"),
            Duration::from_secs(3),
            false,
        )
        .unwrap();
        assert_eq!(out.exit, 0);
        assert_eq!(out.tail, "ready");
    }

    #[test]
    fn failed_check_preserves_both_streams_and_closes_stdin() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let program = dir.path().join("my check");
        fs::write(
            &program,
            "#!/bin/sh\nread line && exit 0\necho \"$1\"\necho failure >&2\nexit 7\n",
        )
        .unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        let out = run(
            dir.path(),
            "'./my check' 'two words'",
            &log,
            Duration::from_secs(3),
            false,
        )
        .unwrap();
        assert_eq!(out.exit, 7);
        assert_eq!(out.tail, "two words\nfailure");
        assert_eq!(
            fs::metadata(log).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn missing_oversized_invalid_or_replaced_hints_do_not_reach_the_model() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let run_check = |script: &str, share| {
            run(
                dir.path(),
                &format!("/bin/sh -c '{script}'"),
                &log,
                Duration::from_secs(3),
                share,
            )
            .unwrap()
        };
        let off = run_check(r#"test -z "$SHIFTKILN_HINT_FILE""#, false);
        assert_eq!(off.exit, 0);
        let success = run_check(r#"echo unused > "$SHIFTKILN_HINT_FILE""#, true);
        assert!(success.hint.is_none());
        fs::write(dir.path().join("secret"), "private").unwrap();
        for script in [
            "exit 1",
            r#"printf "%01025d" 1 > "$SHIFTKILN_HINT_FILE"; exit 1"#,
            r#"printf "bad\033[31m" > "$SHIFTKILN_HINT_FILE"; exit 1"#,
            r#"printf "\377" > "$SHIFTKILN_HINT_FILE"; exit 1"#,
            r#"ln -sf "$PWD/secret" "$SHIFTKILN_HINT_FILE"; exit 1"#,
        ] {
            let result = run_check(script, true);
            assert_eq!(result.exit, 1);
            assert!(result.hint.is_none(), "{script}");
        }
    }

    #[test]
    fn large_output_keeps_bounded_evidence() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let check = "/bin/sh -c 'dd if=/dev/zero bs=1024 count=200 2>/dev/null && echo done'";
        let out = run(dir.path(), check, &log, Duration::from_secs(5), false).unwrap();
        assert_eq!(out.exit, 0);
        assert_eq!(out.tail, "done");
        assert_eq!(fs::metadata(log).unwrap().len(), LOG_LIMIT as u64);
    }

    #[test]
    fn deadline_kills_descendants_and_keeps_output() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let check = "/bin/sh -c 'echo start; (sleep 0.5; touch escaped) & wait'";
        let err = run(dir.path(), check, &log, Duration::from_millis(200), false).unwrap_err();
        assert!(err.to_string().contains("timed out"));
        assert_eq!(fs::read_to_string(log).unwrap(), "start\n");
        std::thread::sleep(Duration::from_millis(550));
        assert!(!dir.path().join("escaped").exists());
    }
}
