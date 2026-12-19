//! A check is a trusted local program. The worker owns its deadline and evidence.
use anyhow::{Context, Result, bail, ensure};
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const LOG_LIMIT: usize = 128 * 1024;
const TAIL_LIMIT: usize = 2048;

#[derive(Debug)]
pub struct Outcome {
    pub passed: bool,
    pub tail: String,
}

fn arguments(command: &str) -> Result<Vec<String>> {
    ensure!(!command.contains('\0'), "check contains a NUL byte");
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
                    bail!("use a single check command, or put shell steps in a trusted script")
                }
                _ => {}
            }
        }
    }
    let args = shlex::split(command).context("unclosed quote or trailing backslash in check")?;
    ensure!(
        args.first().is_some_and(|arg| !arg.trim().is_empty()),
        "check needs an executable"
    );
    Ok(args)
}

pub fn validate(command: &str) -> Result<()> {
    arguments(command).map(drop)
}

pub fn run(worktree: &Path, command: &str, log: &Path, timeout: Duration) -> Result<Outcome> {
    let args = arguments(command)?;
    ensure!(!timeout.is_zero(), "check timeout must be positive");
    let mut file = tempfile::NamedTempFile::new_in(log.parent().context("missing log folder")?)?;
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
    let mut child = Command::new(&args[0])
        .args(&args[1..])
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
        .process_group(0)
        .spawn()
        .with_context(|| format!("could not start check {}", args[0]))?;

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
            ensure!(
                start.elapsed() < timeout,
                "check timed out after {timeout:?}"
            );
            if !pump()? {
                std::thread::sleep(Duration::from_millis(10));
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
    let summary = String::from_utf8_lossy(&data[data.len().saturating_sub(TAIL_LIMIT)..]);
    let tail: String = summary
        .trim()
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect();
    Ok(Outcome {
        passed: status.success(),
        tail: if tail.is_empty() {
            status.to_string()
        } else {
            tail[tail.ceil_char_boundary(tail.len().saturating_sub(TAIL_LIMIT))..].to_owned()
        },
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
            assert!(validate(cmd).is_err(), "{cmd:?}");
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
        )
        .unwrap();
        assert!(out.passed);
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
        )
        .unwrap();
        assert!(!out.passed);
        assert_eq!(out.tail, "two words\nfailure");
        assert_eq!(
            fs::metadata(log).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn large_output_keeps_bounded_evidence() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let check = "/bin/sh -c 'dd if=/dev/zero bs=1024 count=200 2>/dev/null && echo done'";
        let out = run(dir.path(), check, &log, Duration::from_secs(5)).unwrap();
        assert!(out.passed);
        assert_eq!(out.tail, "done");
        assert_eq!(fs::metadata(log).unwrap().len(), LOG_LIMIT as u64);
    }

    #[test]
    fn deadline_kills_descendants_and_keeps_output() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let check = "/bin/sh -c 'echo start; (sleep 0.5; touch escaped) & wait'";
        let err = run(dir.path(), check, &log, Duration::from_millis(200)).unwrap_err();
        assert!(err.to_string().contains("timed out"));
        assert_eq!(fs::read_to_string(log).unwrap(), "start\n");
        std::thread::sleep(Duration::from_millis(550));
        assert!(!dir.path().join("escaped").exists());
    }
}
