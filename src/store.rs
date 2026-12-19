use crate::{
    Meter, Phase, Project, Schedule, State, Status, Task, Usage, check, codex, now, worktree,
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

/// One local queue. Mutations take the short state lock. The worker takes a
/// separate lease, so a long model call never prevents a pause or an enqueue.
#[derive(Clone, Debug)]
pub struct Store {
    pub(crate) home: PathBuf,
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
        let state: State = serde_json::from_slice(&bytes).with_context(|| {
            format!(
                "Cannot read {}. Restore a valid queue before continuing.",
                path.display()
            )
        })?;
        ensure!(
            state.version == 1 && (1..=100).contains(&state.limit),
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
        check::validate(check_command)?;
        if let Some(cmd) = quick {
            check::validate(cmd)?;
        }
        let root = worktree::root(root)?;
        ensure!(
            !self.home.starts_with(&root) && !root.starts_with(&self.home),
            "Keep the queue and the source repository in separate directories"
        );
        let project = Project {
            root,
            check: check_command.trim().into(),
            quick: quick.map(|s| s.trim().into()),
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
                    t.title == title && t.prompt == prompt && t.after == after,
                    "That key belongs to a different task. Inspect it or use a new key."
                );
                return Ok(t.clone());
            }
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
                project: project.clone(),
                title: title.into(),
                prompt: prompt.into(),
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
                implementation: String::new(),
                review: String::new(),
                feedback: String::new(),
                guidance: String::new(),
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
                s.blocker = None;
            }
            Ok(())
        })
    }
    /// Save a desktop edit without undoing an independent CLI update.
    pub fn configure(
        &self,
        original: &(u8, Option<Schedule>),
        limit: u8,
        schedule: Option<Schedule>,
    ) -> Result<()> {
        ensure!(
            (1..=100).contains(&limit),
            "Choose a usage limit from 1 to 100"
        );
        if let Some(s) = &schedule {
            format!("{}-{}", s.start, s.end).parse::<Schedule>()?;
        }
        self.update(|s| {
            let conflict = "Settings changed elsewhere. Reopen Settings and check the new values.";
            if original.0 != limit {
                ensure!(s.limit == original.0 || s.limit == limit, conflict);
                s.limit = limit;
            }
            if original.1 != schedule {
                ensure!(s.schedule == original.1 || s.schedule == schedule, conflict);
                s.schedule = schedule;
            }
            Ok(())
        })
    }
    pub fn set_limit(&self, limit: u8) -> Result<()> {
        ensure!(
            (1..=100).contains(&limit),
            "Choose a usage limit from 1 to 100"
        );
        self.update(|s| {
            s.limit = limit;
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
                t.feedback.clear();
                t.tree.clear();
                t.review.clear();
            }
            t.revised = false;
            t.interrupted = false;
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
            t.status = Status::Cancelled;
            t.note = "Cancelled by user".into();
            Ok(t.clone())
        })
    }
    pub fn refresh(&self) -> Result<Usage> {
        let windows = codex::probe()?;
        self.save_usage(windows)
    }
    pub(crate) fn save_usage(&self, windows: Vec<Meter>) -> Result<Usage> {
        let usage = Usage {
            checked_at: now(),
            windows,
        };
        self.update(|s| {
            s.usage = Some(usage.clone());
            s.recheck = None;
            Ok(usage)
        })
    }
}
