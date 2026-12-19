//! Owner-initiated launch of a finished task. A successful process exit says
//! nothing about whether the person liked the result.
use crate::{State, Store, check, store::private_dir, worktree};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{
    fs::TryLockError,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::AtomicBool,
    time::Duration,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Trial {
    pub id: u64,
    pub commit: String,
    pub log: PathBuf,
    pub output: PathBuf,
    #[serde(skip)]
    command: String,
    #[serde(skip)]
    project: PathBuf,
}

/// Keep a program failure distinct from a Git or configuration error. The
/// latter must never point a person at an older launch's output.
#[derive(Debug)]
pub(crate) struct LaunchExit {
    pub code: i32,
    log: PathBuf,
}

impl std::fmt::Display for LaunchExit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Try exited with {}. See {}",
            self.code,
            self.log.display()
        )
    }
}
impl std::error::Error for LaunchExit {}

// The Mac helper is part of this binary. An identically named file in
// the task cannot replace it. No user or project text is interpolated.
pub(crate) fn program(name: &str) -> Command {
    #[cfg(target_os = "macos")]
    if name == "try-ios" {
        let mut cmd = Command::new("/usr/bin/python3");
        cmd.args(["-I", "-c", include_str!("../scripts/try-ios")]);
        return cmd;
    }
    Command::new(name)
}

pub(crate) fn validate(command: &str) -> Result<String> {
    ensure!(
        command.len() <= 4096 && !command.chars().any(char::is_control),
        "Use one line of up to 4096 bytes for Try"
    );
    let args = check::checked_args(command, None).context("Invalid Try command")?;
    if args[0] == "try-ios" {
        ensure!(
            cfg!(target_os = "macos"),
            "The iOS simulator requires macOS and Xcode"
        );
        ensure!(
            args.len() >= 3,
            "Use try-ios followed by your app scheme and simulator name"
        );
    }
    Ok(command.trim().into())
}

impl Store {
    /// Update just the launcher, even for an existing project. Don't clobber a
    /// newer edit from another window or change the project's check policy.
    pub fn set_launcher(
        &self,
        root: &Path,
        expected: Option<&str>,
        command: Option<&str>,
    ) -> Result<()> {
        let next = command.map(validate).transpose()?;
        self.update(|s| {
            let project = s
                .projects
                .iter_mut()
                .find(|p| p.root == root)
                .context("Connect this repository first")?;
            ensure!(
                project.try_command.as_deref() == expected,
                "The Try command changed. Reopen the project before saving."
            );
            project.try_command = next;
            Ok(())
        })
    }

    /// Pin the command and revision the person saw, even if a CLI edit arrives
    /// while the desktop app is dispatching its background job.
    pub fn trial(&self, state: &State, id: u64) -> Result<Trial> {
        let task = state.task(id)?;
        let commit = task.finished_commit()?;
        let command = state
            .projects
            .iter()
            .find(|p| p.root == task.project.root)
            .and_then(|p| p.try_command.clone())
            .context("Set a Try command for this repository before trying a task")?;
        Ok(Trial {
            id,
            commit: commit.into(),
            project: task.project.root.clone(),
            command,
            log: self.logs(id).join("try.log"),
            output: self.home.join("try").join(id.to_string()),
        })
    }

    pub fn launch(&self, trial: &Trial, stop: &AtomicBool) -> Result<()> {
        let id = trial.id;
        let lease = self.lock_file("try.lock")?;
        match lease.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => anyhow::bail!("Another Try command is running"),
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }
        let state = self.read()?;
        let task = state.task(id)?;
        ensure!(
            self.trial(&state, id)? == *trial,
            "The revision or Try command changed. Review it before launching."
        );
        let dir = self.worktree(id);
        ensure!(
            worktree::committed(&dir, id, &task.base, &task.tree)
                .context("Could not verify task files. Check the worktree before trying again.")?
                .as_deref()
                == Some(&trial.commit),
            "Task branch no longer points to the reviewed commit"
        );
        validate(&trial.command)?;
        private_dir(&self.home.join("checks"))?;
        private_dir(&self.logs(id))?;
        private_dir(&self.home.join("try"))?;
        private_dir(&trial.output)?;
        let outcome = check::run_local(
            &dir,
            &trial.command,
            &trial.log,
            Duration::from_secs(3600),
            false,
            Some((trial, stop)),
            None,
        )?;
        if outcome.exit != 0 {
            return Err(LaunchExit {
                code: outcome.exit,
                log: trial.log.clone(),
            }
            .into());
        }
        Ok(())
    }
}
