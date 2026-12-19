use crate::{
    Phase, Preferences, Project, Provider, QUEUE_VERSION, Quota, Schedule, State, Status, Task,
    Usage, check, now, worktree,
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    env,
    fs::{self, File, TryLockError},
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

/// Input shared by the desktop editor and the CLI. The queue owns the
/// immutable copy used by all sessions for a task.
#[derive(Default)]
pub struct Submission<'a> {
    pub repo: Option<&'a Path>,
    pub title: &'a str,
    pub prompt: &'a str,
    pub acceptance: Option<&'a str>,
    pub key: Option<&'a str>,
    pub after: Option<u64>,
    pub expected: Option<Provider>,
}

/// One local queue. Mutations take the short state lock. The worker takes a
/// separate lease, so a long model call never prevents a pause or an enqueue.
#[derive(Clone, Debug)]
pub struct Store {
    pub(crate) home: PathBuf,
}

/// Migrate on read and persist only on the next normal mutation. The bumped
/// schema keeps old workers from dropping acceptance criteria or blockers.
fn decode_state(bytes: &[u8]) -> Result<State> {
    #[derive(serde::Deserialize)]
    struct Version {
        version: u32,
    }
    let mut state: State = match serde_json::from_slice::<Version>(bytes)?.version {
        1 => {
            let mut old: serde_json::Value = serde_json::from_slice(bytes)?;
            old["implementer"] = "codex".into();
            old["claude"] = serde_json::to_value(Quota::default())?;
            for task in old["tasks"].as_array_mut().context("Missing tasks")? {
                ensure!(task.is_object(), "Invalid legacy task");
                task["implementer"] = "codex".into();
            }
            serde_json::from_value(old)?
        }
        2 => serde_json::from_slice(bytes)?,
        QUEUE_VERSION => return Ok(serde_json::from_slice(bytes)?),
        _ => bail!("Unsupported queue version. Check for a newer Shiftkiln release."),
    };
    // Only a new registration can grant permission to share diagnostics.
    for project in state
        .projects
        .iter_mut()
        .chain(state.tasks.iter_mut().map(|t| &mut t.project))
    {
        project.share_check_hints = false;
    }
    state.version = QUEUE_VERSION;
    Ok(state)
}

impl Store {
    pub fn open(home: Option<PathBuf>) -> Result<Self> {
        let home = match home.or_else(|| env::var_os("SHIFTKILN_HOME").map(PathBuf::from)) {
            Some(path) => path,
            None => {
                let root =
                    PathBuf::from(env::var_os("HOME").context("Set HOME or SHIFTKILN_HOME")?);
                if cfg!(target_os = "macos") {
                    root.join("Library/Application Support/Shiftkiln")
                } else {
                    root.join(".local/share/shiftkiln")
                }
            }
        };
        ensure!(
            !home.as_os_str().is_empty(),
            "Use a dedicated directory for Shiftkiln"
        );
        if !home.try_exists()? {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&home)?;
        }
        let home = home.canonicalize()?;
        let meta = home.metadata()?;
        ensure!(meta.is_dir(), "Shiftkiln needs a directory for queue data");
        ensure!(
            meta.permissions().mode() & 0o022 == 0,
            "Choose a private Shiftkiln directory that others cannot write to"
        );
        Ok(Self { home })
    }
    pub fn home(&self) -> &Path {
        &self.home
    }
    pub fn worktree(&self, id: u64) -> PathBuf {
        self.home.join("work").join(id.to_string())
    }
    pub fn logs(&self, id: u64) -> PathBuf {
        self.home.join("checks").join(id.to_string())
    }
    fn lock_file(&self, name: &str) -> Result<File> {
        Ok(File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(self.home.join(name))?)
    }
    pub(crate) fn lease(&self) -> Result<Option<File>> {
        let f = self.lock_file("worker.lock")?;
        match f.try_lock() {
            Ok(()) => Ok(Some(f)),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(e.into()),
        }
    }
    /// Inspection must work for callers with read-only access to the queue.
    /// Shared probes don't make other observers look like an active worker.
    pub fn online(&self) -> Result<bool> {
        let file = match File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(self.home.join("worker.lock"))
        {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error.into()),
        };
        match file.try_lock_shared() {
            Ok(()) => Ok(false),
            Err(TryLockError::WouldBlock) => Ok(true),
            Err(TryLockError::Error(error)) => Err(error.into()),
        }
    }
    pub fn read(&self) -> Result<State> {
        let path = self.home.join("queue.json");
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(State::default()),
            Err(e) => return Err(e.into()),
        };
        let state = decode_state(&bytes).with_context(|| {
            format!(
                "Cannot read {}. Restore a valid queue before continuing.",
                path.display()
            )
        })?;
        ensure!(
            (1..=100).contains(&state.codex.limit) && (1..=100).contains(&state.claude.limit),
            "Unsupported queue version or limit. Check the queue file."
        );
        if let Some(s) = &state.schedule {
            format!("{}-{}", s.start, s.end).parse::<Schedule>()?;
        }
        Ok(state)
    }
    pub(crate) fn update<T>(&self, f: impl FnOnce(&mut State) -> Result<T>) -> Result<T> {
        let lock = self.lock_file("queue.lock")?;
        lock.lock()?;
        let mut state = self.read()?;
        let out = f(&mut state)?;
        let mut tmp = NamedTempFile::new_in(&self.home)?;
        serde_json::to_writer(&mut tmp, &state)?;
        tmp.write_all(b"\n")?;
        tmp.as_file().sync_all()?;
        tmp.persist(self.home.join("queue.json"))?;
        File::open(&self.home)?.sync_all()?;
        Ok(out)
    }
    pub fn register(
        &self,
        root: &Path,
        check_command: &str,
        quick: Option<&str>,
    ) -> Result<Project> {
        self.register_with_hints(root, check_command, quick, false)
    }

    pub fn register_with_hints(
        &self,
        root: &Path,
        check_command: &str,
        quick: Option<&str>,
        share_check_hints: bool,
    ) -> Result<Project> {
        let full = check::checked_args(check_command, None)?;
        // A repeated command provides no extra evidence. Keep the full timeout.
        let quick = match quick {
            Some(cmd) if check::checked_args(cmd, None)? == full => None,
            other => other,
        };
        let root = worktree::root(root)?;
        ensure!(
            !self.home.starts_with(&root) && !root.starts_with(&self.home),
            "Keep the queue and the source repository in separate directories"
        );
        let project = Project {
            root,
            check: check_command.trim().into(),
            quick: quick.map(|s| s.trim().into()),
            share_check_hints,
        };
        self.update(|state| {
            state.projects.retain(|p| p.root != project.root);
            state.projects.push(project.clone());
            Ok(project)
        })
    }

    /// Resolve the project once. A queued task keeps its approved check command.
    pub fn enqueue(
        &self,
        repo: Option<&Path>,
        title: &str,
        prompt: &str,
        key: Option<&str>,
        after: Option<u64>,
    ) -> Result<Task> {
        self.enqueue_checked(repo, title, prompt, key, after, None)
    }

    /// Require the implementer shown to a user or expected by a submitting
    /// agent. The comparison and insertion happen under the same lock.
    pub fn enqueue_checked(
        &self,
        repo: Option<&Path>,
        title: &str,
        prompt: &str,
        key: Option<&str>,
        after: Option<u64>,
        expected: Option<Provider>,
    ) -> Result<Task> {
        self.submit(Submission {
            repo,
            title,
            prompt,
            key,
            after,
            expected,
            acceptance: None,
        })
    }

    pub fn submit(&self, input: Submission<'_>) -> Result<Task> {
        let Submission {
            repo,
            title,
            prompt,
            acceptance,
            key,
            after,
            expected,
        } = input;
        let acceptance = acceptance.map(str::trim);
        if let Some(criteria) = acceptance {
            ensure!(
                (1..=4096).contains(&criteria.len())
                    && criteria
                        .chars()
                        .all(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t')),
                "Use 1–4096 bytes of acceptance criteria, or omit the field"
            );
        }
        let check_provider = |actual| -> Result<()> {
            ensure!(
                expected.is_none_or(|p| p == actual),
                "The implementer differs from the expected provider. Review the selection before submitting again."
            );
            Ok(())
        };
        let title = title.trim();
        let prompt = prompt.trim();
        ensure!(
            !title.is_empty() && title.len() <= 240 && !title.chars().any(char::is_control),
            "Use a single-line title of 1–240 bytes"
        );
        ensure!(
            !prompt.is_empty()
                && prompt.len() <= 32_768
                && prompt
                    .chars()
                    .all(|c| { !c.is_control() || matches!(c, '\n' | '\r' | '\t') }),
            "Use a task description of 1–32768 bytes"
        );
        if let Some(k) = key {
            ensure!(
                !k.trim().is_empty() && k.len() <= 128 && !k.chars().any(char::is_control),
                "Use a nonempty task key up to 128 bytes"
            );
        }
        let root = repo.map(worktree::root).transpose()?;
        self.update(|s| {
            let parent = after.map(|id| s.task(id)).transpose()?;
            let selected = root.as_ref().or_else(|| parent.map(|p| &p.project.root));
            let project = match selected {
                Some(path) => s.projects.iter().find(|p| &p.root == path),
                None if s.projects.len() <= 1 => s.projects.first(),
                None => bail!("Choose a repository with --repo"),
            }
            .context("Register this repository and its check with shiftkiln init first")?;
            if let Some(p) = parent {
                ensure!(
                    p.project.root == project.root,
                    "A dependency must use the same repository"
                );
            }
            if let Some(k) = key
                && let Some(t) = s
                    .tasks
                    .iter()
                    .find(|t| t.key.as_deref() == Some(k) && t.project.root == project.root)
            {
                ensure!(
                    t.title == title
                        && t.prompt == prompt
                        && t.acceptance.as_deref() == acceptance
                        && t.after == after,
                    "That key belongs to a different task. Inspect it or use a new key."
                );
                check_provider(t.implementer)?;
                return Ok(t.clone());
            }
            check_provider(s.implementer)?;
            ensure!(
                parent.is_none_or(|p| p.status != Status::Cancelled),
                "Choose a dependency that has not been cancelled"
            );
            let id = s
                .tasks
                .last()
                .map_or(0, |t| t.id)
                .checked_add(1)
                .context("Task ID overflow")?;
            let at = now();
            let task = Task {
                id,
                implementer: s.implementer,
                project: project.clone(),
                title: title.into(),
                prompt: prompt.into(),
                acceptance: acceptance.map(str::to_owned),
                key: key.map(Into::into),
                after,
                status: Status::Queued,
                phase: Phase::Prepare,
                created_at: at,
                updated_at: at,
                attempts: 0,
                source_commit: after
                    .is_none()
                    .then(|| worktree::source_commit(&project.root))
                    .transpose()?,
                base: String::new(),
                tree: String::new(),
                local_failure: String::new(),
                commit: None,
                note: String::new(),
                blocker: None,
                implementation: String::new(),
                review: String::new(),
                feedback: String::new(),
                guidance: String::new(),
                previous_question: None,
                revised: false,
                interrupted: false,
            };
            s.tasks.push(task.clone());
            Ok(task)
        })
    }
    pub fn set_paused(&self, paused: bool) -> Result<()> {
        self.update(|s| {
            s.paused = paused;
            if !paused {
                s.codex.blocker = None;
                s.claude.blocker = None;
            }
            Ok(())
        })
    }
    /// Permit the worker to retry this provider without lifting a manual
    /// pause, bypassing a wait or clearing another provider's failure.
    pub fn retry_usage(&self, provider: Provider) -> Result<()> {
        self.update(|s| {
            s.quota_mut(provider).blocker = None;
            Ok(())
        })
    }

    /// Save a desktop edit without undoing an independent CLI update.
    pub fn configure(&self, original: &Preferences, edited: Preferences) -> Result<()> {
        fn merge<T: PartialEq>(field: &mut T, original: &T, edited: T) -> Result<()> {
            if *original != edited {
                ensure!(
                    *field == *original || *field == edited,
                    "Settings changed elsewhere. Reopen Settings and check the new values."
                );
                *field = edited;
            }
            Ok(())
        }
        ensure!(
            [edited.codex_limit, edited.claude_limit]
                .iter()
                .all(|n| (1..=100).contains(n)),
            "Choose a usage limit from 1 to 100"
        );
        if let Some(s) = &edited.schedule {
            format!("{}-{}", s.start, s.end).parse::<Schedule>()?;
        }
        self.update(|s| {
            merge(
                &mut s.implementer,
                &original.implementer,
                edited.implementer,
            )?;
            merge(
                &mut s.codex.limit,
                &original.codex_limit,
                edited.codex_limit,
            )?;
            merge(
                &mut s.claude.limit,
                &original.claude_limit,
                edited.claude_limit,
            )?;
            merge(&mut s.schedule, &original.schedule, edited.schedule)
        })
    }
    pub fn set_implementer(&self, provider: Provider) -> Result<()> {
        self.update(|s| {
            s.implementer = provider;
            Ok(())
        })
    }
    pub fn set_limit(&self, limit: u8) -> Result<()> {
        self.set_provider_limit(Provider::Codex, limit)
    }
    pub fn set_provider_limit(&self, provider: Provider, limit: u8) -> Result<()> {
        ensure!(
            (1..=100).contains(&limit),
            "Choose a usage limit from 1 to 100"
        );
        self.update(|s| {
            s.quota_mut(provider).limit = limit;
            Ok(())
        })
    }
    pub fn set_schedule(&self, schedule: Option<Schedule>) -> Result<()> {
        if let Some(s) = &schedule {
            format!("{}-{}", s.start, s.end).parse::<Schedule>()?;
        }
        self.update(|s| {
            s.schedule = schedule;
            Ok(())
        })
    }
    pub fn retry(&self, id: u64, note: &str) -> Result<Task> {
        ensure!(note.len() <= 4096, "Keep the retry note below 4096 bytes");
        self.update(|s| {
            ensure!(!s.is_active(id), "Wait for the current step to finish");
            let t = s
                .tasks
                .iter_mut()
                .find(|t| t.id == id)
                .context("No task with this ID")?;
            ensure!(t.status == Status::Held, "Only held tasks can be retried");
            // The same worktree is kept. A new instruction always goes through
            // implementation and fresh verification, never straight to commit.
            if !note.trim().is_empty() {
                if !t.base.is_empty() {
                    t.phase = Phase::Implement;
                }
                t.guidance = note.trim().into();
                t.previous_question = t.blocker.take().map(|b| b.reason);
                t.feedback.clear();
                t.tree.clear();
                t.review.clear();
            }
            t.revised = false;
            t.interrupted = false;
            t.blocker = None;
            t.status = Status::Queued;
            t.updated_at = now();
            t.note = "Queued for retry".into();
            Ok(t.clone())
        })
    }
    pub fn cancel(&self, id: u64) -> Result<Task> {
        self.update(|s| {
            ensure!(
                !s.is_active(id),
                "Pause and wait for the current step before cancelling"
            );
            ensure!(
                !s.tasks
                    .iter()
                    .any(|t| t.after == Some(id)
                        && matches!(t.status, Status::Queued | Status::Held)),
                "Cancel dependent tasks first"
            );
            let t = s
                .tasks
                .iter_mut()
                .find(|t| t.id == id)
                .context("No task with this ID")?;
            ensure!(
                matches!(t.status, Status::Queued | Status::Held),
                "Only queued or held tasks can be cancelled"
            );
            t.updated_at = now();
            t.blocker = None;
            t.status = Status::Cancelled;
            t.note = "Cancelled by user".into();
            Ok(t.clone())
        })
    }
    // Keep a slow response from overwriting a newer reading. This lock is
    // separate from queue edits and from the other provider's measurement.
    pub(crate) fn meter_lock(&self, provider: Provider) -> Result<File> {
        self.lock_file(match provider {
            Provider::Claude => "claude-usage.lock",
            Provider::Codex => "codex-usage.lock",
        })
    }

    pub fn refresh(&self, provider: Provider) -> Result<Usage> {
        let guard = self.meter_lock(provider)?;
        guard.try_lock().with_context(|| {
            format!("A {} usage check is already in progress", provider.label())
        })?;
        let windows = provider.probe()?;
        let usage = Usage {
            checked_at: now(),
            windows,
        };
        self.update(|s| {
            let quota = s.quota_mut(provider);
            quota.usage = Some(usage.clone());
            quota.recheck = None;
            Ok(usage)
        })
    }
}
