//! Explicit, local replays. No queue mutation during validation or planning.
//! The test command and credentials always come from the host registration.
use super::{
    Factory, Route,
    files::{Files, slug, yaml},
};
use crate::{
    HumanStatus, Project, Provider, State, Stats, Status, Store, Submission, Task, worktree,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Manifest {
    name: String,
    scope_mode: String,
    tasks: Vec<String>,
    configurations: Option<Vec<Variant>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Variant {
    pub name: String,
    #[serde(rename = "x-shiftkiln")]
    settings: Option<VariantSettings>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct VariantSettings {
    route: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CaseFile {
    title: String,
    prompt: String,
    success_criteria: String,
    starting_repo_refs: Vec<String>,
    #[serde(default, rename = "x-shiftkiln")]
    local: CaseSettings,
}
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct CaseSettings {
    route: Option<String>,
    #[serde(default)]
    steps: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Suite {
    pub name: String,
    pub variants: Vec<Variant>,
    pub cases: Vec<Case>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Case {
    pub id: String,
    pub title: String,
    pub route: String,
    pub base: String,
    pub(crate) prompt: String,
    pub(crate) acceptance: String,
    pub(crate) steps: Vec<String>,
}

pub(super) fn parse(
    files: &Files,
    repo: &str,
    routes: &[Route],
    used: &mut BTreeSet<String>,
) -> Result<BTreeMap<String, Suite>> {
    let mut suites = BTreeMap::new();
    let mut names = BTreeSet::new();
    let check_route = |name: &str| -> Result<()> {
        ensure!(
            routes.iter().any(|r| r.name == name),
            "Unknown benchmark route {name}"
        );
        Ok(())
    };
    for (path, body) in files {
        let Some(id) = path
            .strip_prefix("benchmarks/")
            .and_then(|s| s.strip_suffix("/suite.yaml"))
        else {
            continue;
        };
        slug(id)?;
        let manifest: Manifest = yaml(body).with_context(|| format!("Invalid {path}"))?;
        ensure!(
            manifest.scope_mode == "task",
            "Only full-task replays are supported"
        );
        ensure!(
            !manifest.name.trim().is_empty() && names.insert(manifest.name.clone()),
            "Each benchmark suite needs a unique name"
        );
        ensure!(
            (1..=32).contains(&manifest.tasks.len()),
            "List 1–32 tasks in {path}"
        );
        let variants = manifest.configurations.unwrap_or_else(|| {
            vec![Variant {
                name: "default".into(),
                settings: None,
            }]
        });
        ensure!(!variants.is_empty(), "Empty configuration list in {path}");
        let mut seen = BTreeSet::new();
        for v in &variants {
            slug(&v.name)?;
            ensure!(seen.insert(&v.name), "Duplicate configuration {}", v.name);
            if let Some(settings) = &v.settings {
                check_route(&settings.route)?;
            }
        }
        used.insert(path.clone());
        let mut cases = Vec::new();
        for case in manifest.tasks {
            slug(&case)?;
            let key = format!("benchmarks/{id}/tasks/{case}.yaml");
            let source = files.get(&key).with_context(|| format!("Missing {key}"))?;
            ensure!(used.insert(key.clone()), "Duplicate benchmark task {case}");
            let spec: CaseFile = yaml(source).with_context(|| format!("Invalid {key}"))?;
            ensure!(
                spec.starting_repo_refs.len() == 1,
                "Pin exactly one repository in {key}"
            );
            let base = spec.starting_repo_refs[0]
                .strip_prefix(&format!("github.com:{repo}@"))
                .context("Pin the declared repository as github.com:owner/repository@SHA")?;
            ensure!(
                base.len() == 40 && base.bytes().all(|b| b.is_ascii_hexdigit()),
                "Pin a full 40-digit Git commit in {key}"
            );
            let route = spec.local.route.unwrap_or_else(|| "default".into());
            check_route(&route)?;
            crate::store::validate_task_text(
                &spec.title,
                &spec.prompt,
                Some(&spec.success_criteria),
            )
            .map_err(|_| {
                anyhow::anyhow!("Check the title, prompt and success criteria in {key}")
            })?;
            cases.push(Case {
                id: case,
                title: spec.title,
                route,
                base: base.to_ascii_lowercase(),
                prompt: spec.prompt,
                acceptance: spec.success_criteria,
                steps: crate::review::validate_steps(&spec.local.steps)?,
            });
        }
        suites.insert(
            id.into(),
            Suite {
                name: manifest.name,
                variants,
                cases,
            },
        );
    }
    Ok(suites)
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct ReplayPlan {
    pub fingerprint: String,
    pub checks: String,
    pub suite: String,
    pub variant: String,
    pub implementer: Provider,
    pub tasks: Vec<PlannedCase>,
    #[serde(skip)]
    root: PathBuf,
    #[serde(skip)]
    case: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct PlannedCase {
    pub case: String,
    pub title: String,
    pub base: String,
    pub route: String,
    pub requires_acceptance: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Benchmark {
    pub run: String,
    pub suite: String,
    pub variant: String,
    pub case: String,
    pub stats: Stats,
}

fn registration<'a>(state: &'a State, root: &Path) -> Result<&'a Project> {
    state
        .projects
        .iter()
        .find(|p| p.root == root)
        .context("Reopen the registered repository")
}

// Hash the command strings and hint consent, never the repository path, Try
// launcher, or contents of an external program. The latter can still change.
fn checks(project: &Project) -> String {
    super::files::fingerprint(&BTreeMap::from([
        ("quick".into(), project.quick.clone().unwrap_or_default()),
        ("full".into(), project.check.clone()),
        ("share-hints".into(), project.share_check_hints.to_string()),
    ]))
}

impl Factory {
    fn plan(
        &self,
        project: &Project,
        suite: &str,
        variant: Option<&str>,
        case: Option<&str>,
        provider: Provider,
    ) -> Result<ReplayPlan> {
        let entry = self
            .suites
            .get(suite)
            .context("Unknown suite. Run factory show to list suites.")?;
        let variant = match variant {
            Some(name) => entry
                .variants
                .iter()
                .find(|v| v.name == name)
                .context("Unknown configuration")?,
            None => {
                ensure!(
                    entry.variants.len() == 1,
                    "Choose a configuration with --variant"
                );
                &entry.variants[0]
            }
        };
        let mut tasks = Vec::new();
        for c in entry
            .cases
            .iter()
            .filter(|c| case.is_none_or(|id| c.id == id))
        {
            // Stored factories may predate validation of decoded instructions.
            crate::store::validate_task_text(&c.title, &c.prompt, Some(&c.acceptance))
                .map_err(|_| anyhow::anyhow!("Check benchmark case {suite}/{}", c.id))?;
            let route = variant.settings.as_ref().map_or(&c.route, |s| &s.route);
            let assignment = self.assign(route, provider)?;
            tasks.push(PlannedCase {
                case: c.id.clone(),
                title: c.title.clone(),
                base: c.base.clone(),
                route: route.clone(),
                requires_acceptance: assignment.route.gate.is_some(),
            });
        }
        ensure!(!tasks.is_empty(), "Unknown benchmark case");
        Ok(ReplayPlan {
            fingerprint: self.fingerprint.clone(),
            checks: checks(project),
            suite: suite.into(),
            variant: variant.name.clone(),
            implementer: provider,
            tasks,
            root: project.root.clone(),
            case: case.map(str::to_owned),
        })
    }
}

impl Store {
    pub fn plan_replay(
        &self,
        root: &Path,
        suite: &str,
        variant: Option<&str>,
        case: Option<&str>,
    ) -> Result<ReplayPlan> {
        let root = worktree::root(root)?;
        let state = self.read()?;
        let factory = state
            .factories
            .get(&root)
            .context("Import the project factory first")?;
        let plan = factory.plan(
            registration(&state, &root)?,
            suite,
            variant,
            case,
            state.implementer,
        )?;
        for item in &plan.tasks {
            worktree::require_commit(&root, &item.base)
                .with_context(|| format!("{} needs local commit {}", item.case, item.base))?;
        }
        Ok(plan)
    }

    pub fn queue_replay(&self, plan: &ReplayPlan, run: &str) -> Result<Vec<u64>> {
        slug(run)?;
        // A GUI preview can remain open while a starting commit is pruned.
        for item in &plan.tasks {
            worktree::require_commit(&plan.root, &item.base)?;
        }
        self.update(|s| enqueue_replay(s, plan, run))
    }

    /// Pair by case name, never by queue position. Read both sides in one
    /// snapshot, and reject incomplete selections instead of dropping cases.
    pub fn compare_replays(
        &self,
        root: &Path,
        baseline: &str,
        candidate: &str,
    ) -> Result<Vec<serde_json::Value>> {
        ensure!(baseline != candidate, "Choose two different benchmark runs");
        let root = worktree::root(root)?;
        let state = self.read()?;
        let run = |name: &str| {
            state
                .tasks
                .iter()
                .filter(|t| t.project.root == root)
                .filter_map(|t| {
                    let b = t.benchmark.as_ref()?;
                    (b.run == name).then_some(((&b.suite, &b.case), (t, b)))
                })
                .collect::<BTreeMap<_, _>>()
        };
        let left = run(baseline);
        let right = run(candidate);
        ensure!(
            !left.is_empty() && left.keys().eq(right.keys()),
            "Both runs must contain the same suite and cases. Inspect bench report first."
        );
        let mut pairs = Vec::new();
        for ((suite, case), (a, first)) in left {
            let (b, second) = right[&(suite, case)];
            ensure!(
                a.source_commit == b.source_commit,
                "{case} used different starting commits"
            );
            ensure!(
                a.implementer == b.implementer,
                "{case} used different implementers"
            );
            ensure!(
                checks(&a.project) == checks(&b.project),
                "{case} used different check registrations"
            );
            ensure!(
                a.title == b.title
                    && a.prompt == b.prompt
                    && a.acceptance == b.acceptance
                    && a.steps == b.steps,
                "{case} has different instructions or acceptance criteria"
            );
            // A failure or an unfinished task must not look like a cheaper result.
            let delta = (a.finished_commit().is_ok() && b.finished_commit().is_ok()).then(|| {
                serde_json::json!({
                    "model_calls":second.calls() as i128-first.calls() as i128,
                    "repairs":second.stats.revisions as i128-first.stats.revisions as i128,
                    "checks":second.stats.checks as i128-first.stats.checks as i128,
                    "elapsed_ms":second.stats.elapsed_ms as i128-first.stats.elapsed_ms as i128
                })
            });
            pairs.push(serde_json::json!({
                "suite":suite, "case":case, "baseline":first.report(a,&state,true),
                "candidate":second.report(b,&state,true), "delta":delta
            }));
        }
        Ok(pairs)
    }

    pub fn benchmark_report(
        &self,
        root: &Path,
        run: Option<&str>,
        score: bool,
    ) -> Result<Vec<serde_json::Value>> {
        let root = worktree::root(root)?;
        let state = self.read()?;
        Ok(state
            .tasks
            .iter()
            .filter(|t| t.project.root == root)
            .filter_map(|t| {
                let b = t.benchmark.as_ref()?;
                if run.is_some_and(|r| r != b.run) {
                    return None;
                }
                Some(b.report(t, &state, score))
            })
            .collect())
    }
}

fn enqueue_replay(s: &mut State, plan: &ReplayPlan, run: &str) -> Result<Vec<u64>> {
    let factory = s
        .factories
        .get(&plan.root)
        .context("Factory removed. Review the project again.")?;
    let actual = factory.plan(
        registration(s, &plan.root)?,
        &plan.suite,
        Some(&plan.variant),
        plan.case.as_deref(),
        s.implementer,
    )?;
    ensure!(
        *plan == actual,
        "The factory, provider or local checks changed. Preview this run again."
    );
    let prior: Vec<_> = s
        .tasks
        .iter()
        .filter(|t| t.project.root == plan.root)
        .filter_map(|t| {
            t.benchmark
                .as_ref()
                .filter(|b| b.run == run)
                .map(|b| (t, b))
        })
        .collect();
    if !prior.is_empty() {
        let same = prior.len() == plan.tasks.len()
            && prior.iter().zip(&plan.tasks).all(|((t, b), item)| {
                b.suite == plan.suite
                    && b.variant == plan.variant
                    && b.case == item.case
                    && t.implementer == plan.implementer
                    && checks(&t.project) == plan.checks
                    && t.factory
                        .as_ref()
                        .is_some_and(|f| f.fingerprint == plan.fingerprint)
            });
        ensure!(
            same,
            "Run name already used for a different replay. Inspect the report or use a new name."
        );
        return Ok(prior.iter().map(|(t, _)| t.id).collect());
    }
    let cases = factory.suites[&plan.suite].cases.clone();
    let mut ids = Vec::with_capacity(plan.tasks.len());
    for item in &plan.tasks {
        let c = cases
            .iter()
            .find(|c| c.id == item.case)
            .context("Missing benchmark task")?;
        let trial = Benchmark {
            run: run.to_owned(),
            suite: plan.suite.clone(),
            case: c.id.clone(),
            variant: plan.variant.clone(),
            stats: Stats::default(),
        };
        let input = Submission {
            repo: Some(&plan.root),
            title: &c.title,
            prompt: &c.prompt,
            acceptance: Some(&c.acceptance),
            steps: &c.steps,
            route: Some(&item.route),
            expected: Some(plan.implementer),
            expect_factory: Some(&plan.fingerprint),
            ..Default::default()
        };
        let origin = crate::store::Origin::Replay {
            base: &c.base,
            benchmark: &trial,
        };
        ids.push(Store::append(s, input, origin)?.id);
    }
    Ok(ids)
}

impl Benchmark {
    pub fn identity(&self) -> serde_json::Value {
        serde_json::json!({"run":self.run,"suite":self.suite,"case":self.case,"variant":self.variant})
    }

    pub(crate) fn calls(&self) -> usize {
        self.stats.providers.claude.attempts + self.stats.providers.codex.attempts
    }

    fn report(&self, t: &Task, state: &State, score: bool) -> serde_json::Value {
        let mut row = serde_json::json!({"task":t.id,"run":self.run,"suite":self.suite,"case":self.case,
            "variant":self.variant,"checks":checks(&t.project),"factory":t.factory.as_ref().map(|f|f.summary()),"implementer":t.implementer,
            "base":t.source_commit,"commit":t.commit,"phase":t.phase,"status":t.status,
            "owner_clarification":!t.guidance.trim().is_empty(),
            "running":state.is_active(t.id),"model_calls":self.calls(),"stats":self.stats});
        if score {
            row["score"] = self.score(t);
        }
        row
    }
    pub fn score(&self, t: &Task) -> serde_json::Value {
        // A held task may still be retried. Avoid turning unfinished work,
        // missing usage measurements or an untried result into a zero.
        let done = t.finished_commit().is_ok();
        let accepted = match t.human.status() {
            HumanStatus::Accepted => Some(true),
            HumanStatus::ChangesRequested => Some(false),
            _ => None,
        };
        let first_pass = done.then_some(
            t.attempts == 1
                && self.stats.failures == 0
                && self.stats.revisions == 0
                && self.stats.revision_limits == 0
                && self.stats.needs_input == 0
                && self.stats.interruptions == 0
                && self.stats.limits == 0,
        );
        serde_json::json!({"verified":(done || t.status==Status::Cancelled).then_some(done),
            "first_pass":first_pass,"accepted":accepted})
    }
}

/// Deliberately separate from the active workflow and from queueing a replay.
/// Only the title, explicit criteria and owner-entered Try steps enter the case.
impl Store {
    pub fn draft_regression(&self, id: u64) -> Result<PathBuf> {
        use serde_json::json;
        let state = self.read()?;
        let t = state.task(id)?;
        ensure!(
            matches!(t.status, Status::Done | Status::Held) && !t.base.is_empty(),
            "Choose a held or completed task with a known starting revision"
        );
        worktree::require_commit(&t.project.root, &t.base)?;
        let factory = state
            .factories
            .get(&t.project.root)
            .context("Import a project factory before saving a regression case")?;
        let route = t
            .factory
            .as_ref()
            .map_or("default", |f| f.route.name.as_str());
        let suite = format!("regression-{id}");
        let case = format!("task-{id}");
        let criteria = t
            .acceptance
            .as_deref()
            .or_else(|| t.steps.first().map(|s| s.as_str()))
            .unwrap_or("Describe one observable result before using this draft.");
        let manifest = json!({"name":format!("Regression {id}"),"scopeMode":"task","tasks":[case]});
        let spec = json!({"title":t.title,"prompt":t.title,"successCriteria":criteria,
            "startingRepoRefs":[format!("github.com:{}@{}",factory.repository,t.base)],
            "x-shiftkiln":{"route":route,"steps":t.steps}});
        let files = Files::from([
            (
                format!("benchmarks/{suite}/suite.yaml"),
                serde_json::to_string_pretty(&manifest)?,
            ),
            (
                format!("benchmarks/{suite}/tasks/{case}.yaml"),
                serde_json::to_string_pretty(&spec)?,
            ),
        ]);
        // Reject an unavailable route or invalid case before creating anything.
        parse(
            &files,
            &factory.repository,
            &factory.routes,
            &mut BTreeSet::new(),
        )?;
        let notes = json!({
            "source_task":id,"base":t.base,"candidate":t.tree,"result_commit":t.commit,
            "checks_fingerprint":checks(&t.project),"factory":factory.fingerprint,
            "source_factory":t.factory.as_ref().map(|f| &f.fingerprint),
            "reason":t.verification.repeat().unwrap_or_else(|| if t.human.fix_id.is_some() {"correction"} else if t.status==Status::Held {"held"} else {"owner_selection"}),
            "attempts":t.attempts,"last_check":t.verification.last_check().map(|r|r.summary()),
            "next":"Describe the observed problem and one expected result. Reproduce on the base, confirm on the fix, and inspect the case before copying the benchmarks subfolder into the project workflow. Replays need separate approval."
        });
        let dir = self.home().join("regressions");
        crate::store::private_dir(&dir)?;
        let prepared = tempfile::Builder::new()
            .prefix(&format!("{suite}-"))
            .tempdir_in(dir)?;
        super::files::write_new(&files, &prepared.path().join("draft"))?;
        use std::{io::Write, os::unix::fs::OpenOptionsExt};
        let mut note = std::fs::File::options()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(prepared.path().join("notes.json"))?;
        note.write_all(&serde_json::to_vec_pretty(&notes)?)?;
        Ok(prepared.keep())
    }
}
