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
    /// Exact revisions selected when drafting. Empty keeps project memory private.
    pub specs: &'a [i64],
    pub acceptance: Option<&'a str>,
    pub steps: &'a [String],
    pub guide_from: Option<u64>,
    pub key: Option<&'a str>,
    pub after: Option<u64>,
    pub also_after: &'a [u64],
    /// Optional task selection. `expected` only asserts the resulting choice.
    pub implementer: Option<Provider>,
    pub expected: Option<Provider>,
    pub expect_review: Option<crate::ReviewMode>,
    pub expect_research: Option<bool>,
    pub research: Option<bool>,
    pub route: Option<&'a str>,
    /// Empty means the caller saw a repository without a definition.
    pub expect_factory: Option<&'a str>,
}

pub(crate) fn validate_task_text(
    title: &str,
    prompt: &str,
    acceptance: Option<&str>,
) -> Result<()> {
    ensure!(
        acceptance.is_none_or(|criteria| plain_text(criteria, 4096)),
        "Use 1–4096 bytes of acceptance criteria, or omit the field"
    );
    ensure!(
        !title.trim().is_empty() && title.len() <= 240 && !title.chars().any(char::is_control),
        "Use a single-line title of 1–240 bytes"
    );
    ensure!(
        plain_text(prompt, 32_768),
        "Use a task description of 1–32768 bytes"
    );
    Ok(())
}

impl Submission<'_> {
    // The repository and key already match. Compare normalized content and
    // resolved guide steps separately from assertions on the pinned plan.
    fn matches_request(&self, task: &Task, steps: &[String]) -> bool {
        let same_route = match &task.factory {
            Some(factory) => factory.route.name == self.route.unwrap_or("default"),
            None => self.route.is_none(),
        };
        same_route
            && self.implementer.is_none_or(|p| p == task.implementer)
            && task.title == self.title
            && task.prompt == self.prompt
            && task
                .specs
                .iter()
                .map(|item| item.id)
                .eq(self.specs.iter().copied())
            && task.acceptance.as_deref() == self.acceptance
            && task.steps == steps
            && task.guide_from == self.guide_from
            && task.after == self.after
            && task.also_after == self.also_after
    }
}

/// Callers cannot bypass approval or override a Git base through Submission.
/// Only a confirmed owner correction or a validated replay uses these paths.
pub(crate) enum Origin<'a> {
    New(&'a Store),
    Correction,
    Replay {
        base: &'a str,
        benchmark: &'a crate::Benchmark,
    },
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
    let version = serde_json::from_slice::<Version>(bytes)?.version;
    let mut state: State = match version {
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
        2..=6 => serde_json::from_slice(bytes)?,
        // v7 already has tree-bound receipts. Keep them intact and default to
        // separate review and no extra sessions on every existing task.
        7 | 8 | QUEUE_VERSION => return Ok(serde_json::from_slice(bytes)?),
        _ => bail!("Unsupported queue version. Check for a newer Shiftkiln release."),
    };
    // The previous worker ran the full check before review. Finish its current
    // candidate in that order, without repeating checks or losing approvals.
    for t in &mut state.tasks {
        t.verification = Default::default();
        t.verification.legacy_order = matches!(
            t.phase,
            Phase::QuickCheck | Phase::Check | Phase::Review | Phase::Commit
        );
    }
    if version == 6 {
        return Ok(state);
    }
    state.factories.clear();
    for t in &mut state.tasks {
        t.factory = None;
        t.correction = false;
        t.benchmark = None;
        t.also_after.clear();
        t.integrated_commits.clear();
    }
    if version == 5 {
        return Ok(state);
    }
    state.parallel = false;
    state.second = None;
    if version == 4 {
        return Ok(state);
    }
    // Preserve v3 diagnostic consent. Legacy data cannot opt into a launcher.
    for project in state
        .projects
        .iter_mut()
        .chain(state.tasks.iter_mut().map(|t| &mut t.project))
    {
        if version < 3 {
            project.share_check_hints = false;
        }
        project.try_command = None;
    }
    for task in &mut state.tasks {
        task.human = Default::default();
        task.steps.clear();
        task.guide_from = None;
    }
    Ok(state)
}

/// Nonblank and within the byte limit, with no control characters but
/// line breaks and tabs.
pub(crate) fn plain_text(text: &str, max: usize) -> bool {
    !text.trim().is_empty()
        && text.len() <= max
        && text
            .chars()
            .all(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
}

pub(crate) fn private_dir(dir: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    ensure!(!dir.is_symlink(), "Expected a private directory");
    Ok(())
}

impl Store {
    pub fn open(home: Option<PathBuf>) -> Result<Self> {
        Self::open_home(home, true)
    }

    /// Inspect without initializing a missing queue directory.
    pub fn inspect(home: Option<PathBuf>) -> Result<Self> {
        Self::open_home(home, false)
    }

    fn open_home(home: Option<PathBuf>, create: bool) -> Result<Self> {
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
        if create && !home.try_exists()? {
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
    pub(crate) fn lock_file(&self, name: &str) -> Result<File> {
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
        // A status reader briefly takes a shared lock on this same file.
        // Only retry if we can prove there is no exclusive worker. Bound the
        // wait in case a reader keeps the file locked indefinitely.
        let start = std::time::Instant::now();
        loop {
            match f.try_lock() {
                Ok(()) => return Ok(Some(f)),
                Err(TryLockError::Error(e)) => return Err(e.into()),
                Err(TryLockError::WouldBlock) => {}
            }
            match f.try_lock_shared() {
                Ok(()) => f.unlock()?,
                Err(TryLockError::WouldBlock) => return Ok(None),
                Err(TryLockError::Error(e)) => return Err(e.into()),
            }
            ensure!(
                start.elapsed() < std::time::Duration::from_millis(100),
                "A status reader is holding the worker lock. Try again."
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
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
        let mut state = self.load()?;
        state.version = QUEUE_VERSION;
        Ok(state)
    }

    // Decode legacy fields, but retain the disk version until we hold both
    // locks. Even a new registration must not strand a running older worker.
    fn load(&self) -> Result<State> {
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
        ensure!(
            state.second.is_none()
                || state
                    .active
                    .as_ref()
                    .zip(state.second.as_ref())
                    .is_some_and(|(a, b)| a.id != b.id),
            "Invalid concurrent task claims"
        );
        if let Some(s) = &state.schedule {
            format!("{}-{}", s.start, s.end).parse::<Schedule>()?;
        }
        Ok(state)
    }
    pub(crate) fn upgrade_for_worker(&self, lease: &File) -> Result<()> {
        if self.load()?.version != QUEUE_VERSION {
            self.transaction(Some(lease), |_| Ok(()))?;
        }
        Ok(())
    }

    pub(crate) fn update<T>(&self, f: impl FnOnce(&mut State) -> Result<T>) -> Result<T> {
        self.transaction(None, f)
    }
    fn transaction<T>(
        &self,
        worker: Option<&File>,
        f: impl FnOnce(&mut State) -> Result<T>,
    ) -> Result<T> {
        let lock = self.lock_file("queue.lock")?;
        lock.lock()?;
        let mut state = self.load()?;
        let _upgrade_lease = if state.version != QUEUE_VERSION && worker.is_none() {
            Some(self.lease()?.context("An older Shiftkiln worker is running. Finish its current step and quit it before upgrading the queue.")?)
        } else {
            None
        };
        state.version = QUEUE_VERSION;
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
        self.register_project(root, check_command, quick, share_check_hints, None)
    }

    pub fn register_project(
        &self,
        root: &Path,
        check_command: &str,
        quick: Option<&str>,
        share_check_hints: bool,
        try_command: Option<&str>,
    ) -> Result<Project> {
        let try_command = try_command.map(crate::launch::validate).transpose()?;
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
            try_command,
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
            ..Default::default()
        })
    }

    pub fn submit(&self, input: Submission<'_>) -> Result<Task> {
        self.update(|s| Self::append(s, input, Origin::New(self)))
    }

    pub(crate) fn append(s: &mut State, input: Submission<'_>, origin: Origin<'_>) -> Result<Task> {
        let correction = matches!(origin, Origin::Correction);
        let input = Submission {
            title: input.title.trim(),
            prompt: input.prompt.trim(),
            acceptance: input.acceptance.map(str::trim),
            ..input
        };
        let Submission {
            repo,
            steps,
            guide_from,
            title,
            prompt,
            specs,
            acceptance,
            key,
            after,
            also_after,
            implementer,
            expected,
            expect_review,
            expect_research,
            research,
            route,
            expect_factory,
        } = input;
        let check_agents = |t: &Task| -> Result<()> {
            ensure!(
                expect_review.is_none_or(|mode| mode == t.review_mode())
                    && expect_research.is_none_or(|on| on == t.agents.research)
                    && research.is_none_or(|on| on == t.agents.research),
                "Review or research differs from the expected plan. Confirm the agent settings before submitting."
            );
            Ok(())
        };
        let check_factory = |actual: Option<&str>| -> Result<()> {
            ensure!(
                expect_factory.is_none_or(|p| p == actual.unwrap_or_default()),
                "Factory changed. Inspect it before submitting again."
            );
            Ok(())
        };
        validate_task_text(title, prompt, acceptance)?;
        let check_provider = |actual| -> Result<()> {
            ensure!(
                expected.is_none_or(|p| p == actual),
                "The implementer differs from the expected provider. Review the selection before submitting again."
            );
            Ok(())
        };
        if let Some(k) = key {
            ensure!(
                !k.trim().is_empty() && k.len() <= 128 && !k.chars().any(char::is_control),
                "Use a nonempty task key up to 128 bytes"
            );
        }
        // Replay plans already carry a canonical, registered root and a
        // validated commit. Never invoke Git once per case under the queue lock.
        let root = match origin {
            Origin::Replay { .. } => Some(repo.context("Missing replay repository")?.to_owned()),
            _ => repo.map(worktree::root).transpose()?,
        };
        let parent = after.map(|id| s.task(id)).transpose()?;
        let guide = guide_from.map(|id| s.task(id)).transpose()?;
        let selected = root
            .as_ref()
            .or_else(|| parent.or(guide).map(|p| &p.project.root));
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
        ensure!(
            also_after.is_empty() || after.is_some() && also_after.len() < 16,
            "Use up to 16 prerequisites"
        );
        for (i, &id) in also_after.iter().enumerate() {
            let extra = s.task(id)?;
            ensure!(
                Some(id) != after && !also_after[..i].contains(&id),
                "Specify each prerequisite once"
            );
            ensure!(
                extra.project.root == project.root && extra.status != Status::Cancelled,
                "Choose a non-cancelled prerequisite from this project"
            );
        }
        let steps = if let Some(source) = guide {
            ensure!(
                steps.is_empty(),
                "Choose a previous guide or supply your own steps"
            );
            ensure!(
                source.project.root == project.root,
                "Reuse a guide from this repository"
            );
            source.finished_commit()?;
            source.guide()
        } else {
            crate::review::validate_steps(steps)?
        };
        if let Some(k) = key
            && let Some(t) = s
                .tasks
                .iter()
                .find(|t| t.key.as_deref() == Some(k) && t.project.root == project.root)
        {
            ensure!(
                input.matches_request(t, &steps),
                "That key belongs to a different task. Inspect it or use a new key."
            );
            check_provider(t.implementer)?;
            check_agents(t)?;
            check_factory(t.factory.as_ref().map(|f| f.fingerprint.as_str()))?;
            return Ok(t.clone());
        }
        let implementer = implementer.unwrap_or(s.implementer);
        check_provider(implementer)?;
        let active = s.factories.get(&project.root);
        check_factory(active.map(|f| f.fingerprint.as_str()))?;
        ensure!(
            route.is_none() || active.is_some(),
            "Import a factory before choosing a route"
        );
        let factory = if correction {
            // A confirmed correction carries the original guidance, even
            // after a new import. Never attach a newly imported route.
            let pinned = parent.context("Missing correction parent")?.factory.clone();
            ensure!(
                pinned
                    .as_ref()
                    .and_then(|f| f.route.implementer)
                    .is_none_or(|p| p == implementer),
                "This correction requires the original route's implementer. Review provider settings."
            );
            pinned
        } else {
            active
                .map(|f| f.assign(route.unwrap_or("default"), implementer))
                .transpose()?
        };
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
        let pinned = match origin {
            Origin::New(store) if !specs.is_empty() => {
                crate::memory::Memory::pin(store, &project.root, specs)?
            }
            _ => Vec::new(),
        };
        let task = Task {
            id,
            implementer,
            agents: if matches!(origin, Origin::New(_)) {
                crate::AgentSettings {
                    research: research.unwrap_or(s.agents.research),
                    ..s.agents
                }
            } else {
                Default::default()
            },
            research_notes: String::new(),
            // Try uses the current registration, never a command from task data.
            project: Project {
                try_command: None,
                ..project.clone()
            },
            title: title.into(),
            prompt: prompt.into(),
            specs: pinned,
            acceptance: acceptance.map(str::to_owned),
            steps,
            guide_from,
            human: Default::default(),
            key: key.map(Into::into),
            after,
            also_after: also_after.to_vec(),
            integrated_commits: Vec::new(),
            factory,
            correction,
            benchmark: match origin {
                Origin::Replay { benchmark, .. } => Some(benchmark.clone()),
                _ => None,
            },
            status: Status::Queued,
            phase: Phase::Prepare,
            created_at: at,
            updated_at: at,
            attempts: 0,
            source_commit: match origin {
                Origin::Replay { base, .. } => Some(base.to_owned()),
                _ if after.is_none() => Some(worktree::source_commit(&project.root)?),
                _ => None,
            },
            base: String::new(),
            tree: String::new(),
            local_failure: String::new(),
            verification: Default::default(),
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
        check_agents(&task)?;
        s.tasks.push(task.clone());
        Ok(task)
    }
    /// The owner supplies an already combined commit. Never merge or modify
    /// a source branch, even if Git could resolve all siblings automatically.
    pub fn integrate(&self, id: u64, base: &str) -> Result<Task> {
        let state = self.read()?;
        let commits = state.integration_sources(id)?;
        let repo = &state.task(id)?.project.root;
        worktree::check_ancestors(repo, base, &commits)?;
        self.update(|s| {
            ensure!(
                s.integration_sources(id)? == commits && s.task(id)?.project.root == *repo,
                "The prerequisites changed. Review the combined commit again."
            );
            let task = s.task_mut(id).context("Missing task")?;
            task.source_commit = Some(base.to_owned());
            task.integrated_commits = commits;
            task.updated_at = now();
            Ok(task.clone())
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
            merge(&mut s.parallel, &original.parallel, edited.parallel)?;
            merge(&mut s.foreman, &original.foreman, edited.foreman)?;
            merge(
                &mut s.claude_review_fallback,
                &original.claude_review_fallback,
                edited.claude_review_fallback,
            )?;
            merge(
                &mut s.agents.review,
                &original.agents.review,
                edited.agents.review,
            )?;
            merge(
                &mut s.agents.research,
                &original.agents.research,
                edited.agents.research,
            )?;
            merge(
                &mut s.agents.include_workflows,
                &original.agents.include_workflows,
                edited.agents.include_workflows,
            )?;
            merge(&mut s.schedule, &original.schedule, edited.schedule)
        })
    }
    pub fn set_parallel(&self, parallel: bool) -> Result<()> {
        self.update(|s| {
            s.parallel = parallel;
            Ok(())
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
            let t = s.task_mut(id).context("No task with this ID")?;
            ensure!(t.status == Status::Held, "Only held tasks can be retried");
            let note = note.trim();
            let needs_answer = t.needs_input();
            ensure!(
                !needs_answer || !note.is_empty(),
                "Answer the pending question with a retry note before restarting."
            );
            // The same worktree is kept. A new instruction always goes through
            // implementation and fresh verification, never straight to commit.
            if !note.is_empty() {
                ensure!(t.phase!=Phase::Integration,"Retry the combined check without a note. To replace this base, cancel and requeue the task.");
                if !t.base.is_empty() && t.phase != Phase::Research {
                    t.phase = Phase::Implement;
                }
                t.guidance = note.into();
                if needs_answer {
                    t.previous_question = t.blocker.as_ref().map(|b| b.message().to_owned());
                } else {
                    t.previous_question = None;
                }
                t.feedback.clear();
                t.tree.clear();
                t.verification.reset();
                t.review.clear();
            }
            // Retrying an interrupted check is a local operation. A failed
            // rerun must not silently replenish a spent model repair.
            let local_rerun = note.is_empty()
                && matches!(t.phase, Phase::QuickCheck | Phase::Check)
                && t.verification.last_check().is_some_and(|r| {
                    r.phase == t.phase
                        && r.attempt == t.attempts
                        && r.tree == t.tree
                        && r.outcome() == "incomplete"
                });
            if !local_rerun {
                t.revised = false;
            }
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
                !s.tasks.iter().any(|t| t.dependencies().any(|p| p == id)
                    && matches!(t.status, Status::Queued | Status::Held)),
                "Cancel dependent tasks first"
            );
            let t = s.task_mut(id).context("No task with this ID")?;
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
        self.refresh_with_limit(provider).map(|(usage, _)| usage)
    }

    /// Return the reading and the provider limit in effect when it was saved.
    pub fn refresh_with_limit(&self, provider: Provider) -> Result<(Usage, u8)> {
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
            Ok((usage, quota.limit))
        })
    }
}
