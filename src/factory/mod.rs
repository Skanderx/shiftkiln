//! A deliberately small, offline profile of Open Factory Spec v0.2.0.
//! A definition contributes text and required decisions, never code to run.
mod benchmark;
mod files;
pub use benchmark::{Benchmark, ReplayPlan, Suite};

use crate::Provider;
use anyhow::{Context, Result, bail, ensure};
use files::{Files, markdown, slug, yaml};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

const VERSION: &str = "0.2.0";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Factory {
    pub schema_version: String,
    pub name: String,
    pub repository: String,
    pub fingerprint: String,
    pub routes: Vec<Route>,
    pub suites: BTreeMap<String, Suite>,
    files: Files,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Route {
    pub name: String,
    pub implementer: Option<Provider>,
    pub reviewer: Provider,
    pub implement_worker: String,
    pub review_worker: String,
    pub implementation: String,
    pub review: String,
    pub gate: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Definition {
    schema_version: String,
    name: String,
    repositories: Vec<Repository>,
    worker_defaults: Empty,
    blueprint: Blueprint,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Repository {
    owner: String,
    name: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Blueprint {
    worker: String,
    start: Start,
    stages: BTreeMap<String, Stage>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Start {
    to: Entry,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum Entry {
    Single(String),
    Cases(Vec<Case>),
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    stage: String,
    when: String,
}

impl Entry {
    /// Explicit labels avoid asking another model to route a task. No authored
    /// condition can skip validation, read-only review, or a usage preflight.
    fn routes(self) -> Result<BTreeMap<String, String>> {
        let cases = match self {
            Self::Single(name) => return Ok(BTreeMap::from([("default".into(), name)])),
            Self::Cases(cases) => cases,
        };
        ensure!((1..=12).contains(&cases.len()), "Use 1–12 routes");
        let mut routes = BTreeMap::new();
        let count = cases.len();
        for (i, case) in cases.into_iter().enumerate() {
            let name = if i + 1 == count {
                ensure!(
                    case.when == "otherwise",
                    "End the route list with 'otherwise'"
                );
                "default"
            } else {
                let name = case
                    .when
                    .strip_prefix("route is ")
                    .context("Use 'route is <name>' or a final 'otherwise'")?;
                slug(name)?;
                ensure!(name != "default", "Reserve default for the final route");
                name
            };
            ensure!(
                routes.insert(name.to_owned(), case.stage).is_none(),
                "Duplicate route {name}"
            );
        }
        Ok(routes)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stage {
    worker: String,
    prompt: Prompt,
    to: String,
    #[serde(default)]
    gates: BTreeMap<String, Acceptance>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Acceptance {
    prompt: String,
    outputs: String,
}
#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Prompt {
    Inline(String),
    File { file: String },
}

impl Stage {
    fn guidance(
        &self,
        files: &Files,
        shared: &str,
        role: &str,
        used: &mut BTreeSet<String>,
    ) -> Result<(Option<Provider>, String)> {
        let (worker, body) = worker(files, &self.worker, role, used)?;
        let stage = match &self.prompt {
            Prompt::Inline(text) => text,
            Prompt::File { file } => {
                let id = file
                    .strip_prefix("stages/")
                    .and_then(|s| s.strip_suffix(".md"))
                    .context("Use stages/<name>.md")?;
                slug(id)?;
                used.insert(file.clone());
                files.get(file).with_context(|| format!("Missing {file}"))?
            }
        };
        ensure!(!stage.trim().is_empty(), "Empty stage guidance");
        let mut guidance = format!("{shared}\n\n{body}\n\n{stage}");
        // Local skills override shared skills with the same directory name.
        let mut skills = BTreeMap::new();
        for prefix in [
            "skills/".to_string(),
            format!("workers/{}/skills/", self.worker),
        ] {
            for (path, text) in files {
                if let Some(name) = path
                    .strip_prefix(&prefix)
                    .and_then(|s| s.strip_suffix("/SKILL.md"))
                {
                    slug(name)?;
                    let (meta, body) =
                        markdown::<Skill>(text).with_context(|| format!("Invalid {path}"))?;
                    ensure!(
                        meta.name == name && !meta.description.trim().is_empty(),
                        "Skill must have a matching name and description in {path}"
                    );
                    used.insert(path.clone());
                    skills.insert(name, (meta.description, body));
                }
            }
        }
        for (name, (description, text)) in skills {
            guidance.push_str(&format!("\n\nSkill {name} · {description}\n{text}"));
        }
        ensure!(
            guidance.len() <= 16 * 1024,
            "Limit combined guidance to 16 KiB per role"
        );
        Ok((worker.provider()?, guidance))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Skill {
    name: String,
    description: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Worker {
    worker_role: String,
    harness: Option<Harness>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Harness {
    #[serde(rename = "type")]
    kind: String,
}

impl Worker {
    fn provider(&self) -> Result<Option<Provider>> {
        Ok(match self.harness.as_ref().map(|h| h.kind.as_str()) {
            Some("claude-code") => Some(Provider::Claude),
            Some("codex") => Some(Provider::Codex),
            None => None,
            Some(other) => bail!("Unsupported harness {other}. Choose claude-code or codex."),
        })
    }
}

fn worker<'a>(
    files: &'a Files,
    name: &str,
    role: &str,
    used: &mut BTreeSet<String>,
) -> Result<(Worker, &'a str)> {
    slug(name)?;
    let path = format!("workers/{name}/worker.md");
    let text = files
        .get(&path)
        .with_context(|| format!("Missing {path}"))?;
    let (worker, prompt) = markdown::<Worker>(text).with_context(|| format!("Invalid {path}"))?;
    ensure!(
        worker.worker_role == role,
        "{path} must declare workerRole: {role}"
    );
    used.insert(path);
    Ok((worker, prompt))
}

impl Factory {
    pub fn load(dir: &Path) -> Result<Self> {
        Self::parse(files::load(dir)?)
    }

    fn parse(files: Files) -> Result<Self> {
        let def: Definition = yaml(files.get("factory.yaml").context("Missing factory.yaml")?)
            .context("Invalid factory.yaml for Shiftkiln’s Open Factory profile")?;
        ensure!(
            def.schema_version == VERSION,
            "Expected schemaVersion {VERSION}"
        );
        ensure!(
            !def.name.trim().is_empty()
                && def.name.len() <= 128
                && !def.name.chars().any(char::is_control),
            "Use a short, single-line factory name"
        );
        let [repo] = def.repositories.as_slice() else {
            bail!("Choose exactly one repository per local factory")
        };
        slug(&repo.owner)?;
        slug(&repo.name)?;
        let repository = format!("{}/{}", repo.owner, repo.name);
        let Empty {} = def.worker_defaults;
        let flow = def.blueprint;
        let mut used = BTreeSet::from(["factory.yaml".to_owned()]);
        let (foreman, shared) = worker(&files, &flow.worker, "foreman", &mut used)?;
        ensure!(
            foreman.harness.is_none(),
            "The local scheduler coordinates work without a model"
        );
        for name in flow.stages.keys() {
            slug(name)?;
            ensure!(
                !matches!(name.as_str(), "start" | "end" | "foreman"),
                "Reserved stage {name}"
            );
        }
        let mut routes = Vec::new();
        let mut reached = BTreeSet::new();
        for (name, start) in flow.start.to.routes()? {
            let implement = flow
                .stages
                .get(&start)
                .with_context(|| format!("Unknown start stage {start}"))?;
            let review = flow
                .stages
                .get(&implement.to)
                .context("Implementation must lead to independent review")?;
            ensure!(
                review.to == "end" && implement.gates.is_empty(),
                "Use implementation → review → end, with gates on review only"
            );
            reached.insert(start);
            reached.insert(implement.to.clone());
            let (implementer, implementation) =
                implement.guidance(&files, shared, "implement", &mut used)?;
            let (reviewer, review_text) = review.guidance(&files, shared, "review", &mut used)?;
            ensure!(
                reviewer.is_none_or(|p| p == Provider::Codex),
                "Codex must review every route"
            );
            let gate = if review.gates.is_empty() {
                None
            } else {
                let gate = review
                    .gates
                    .get("accept")
                    .context("Use the 'accept' human gate")?;
                ensure!(
                    review.gates.len() == 1
                        && gate.outputs == "accepted"
                        && !gate.prompt.trim().is_empty()
                        && gate.prompt.len() <= 512,
                    "Use a single accept gate with a prompt up to 512 bytes and outputs: accepted"
                );
                Some(gate.prompt.clone())
            };
            routes.push(Route {
                name,
                implementer,
                reviewer: Provider::Codex,
                implement_worker: implement.worker.clone(),
                review_worker: review.worker.clone(),
                implementation,
                review: review_text,
                gate,
            });
        }
        ensure!(
            reached.len() == flow.stages.len(),
            "Unreachable stage in local workflow"
        );
        let suites = benchmark::parse(&files, &repository, &routes, &mut used)?;
        for key in files.keys() {
            ensure!(
                used.contains(key),
                "Unsupported or unreferenced factory file {key}"
            );
        }
        Ok(Self {
            schema_version: def.schema_version,
            name: def.name,
            repository,
            fingerprint: files::fingerprint(&files),
            routes,
            suites,
            files,
        })
    }

    pub fn init(repository: &str, dir: &Path) -> Result<Self> {
        let (owner, name) = repository.split_once('/').context("Use owner/repository")?;
        slug(owner)?;
        slug(name)?;
        let mut files = Files::new();
        files.insert(
            "factory.yaml".into(),
            format!(
                r#"schemaVersion: "0.2.0"
name: "{name}"
repositories:
  - owner: "{owner}"
    name: "{name}"
workerDefaults: {{}}
blueprint:
  worker: foreman
  start:
    to: implement
  stages:
    implement:
      worker: builder
      prompt: Make the smallest complete change and cover it with a regression test.
      to: review
    review:
      worker: reviewer
      prompt: Check the acceptance criteria and identify any untested failure modes.
      to: end
"#
            ),
        );
        for (name, role, instruction) in [
            (
                "foreman",
                "foreman",
                "Follow the repository guide. Keep work scoped to the requested change.",
            ),
            (
                "builder",
                "implement",
                "Preserve existing behavior outside the task.",
            ),
            (
                "reviewer",
                "review",
                "Report concrete problems with a reproducible example.",
            ),
        ] {
            let harness = if role == "review" {
                "harness:\n  type: codex\n"
            } else {
                ""
            };
            files.insert(
                format!("workers/{name}/worker.md"),
                format!("---\nworkerRole: {role}\n{harness}---\n{instruction}\n"),
            );
        }
        let factory = Self::parse(files)?;
        factory.export(dir)?;
        Ok(factory)
    }

    pub fn export(&self, dir: &Path) -> Result<()> {
        files::write_new(&self.files, dir)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Assignment {
    pub name: String,
    pub fingerprint: String,
    pub route: Route,
}

impl Assignment {
    pub fn summary(&self) -> serde_json::Value {
        serde_json::json!({"name":self.name,"fingerprint":self.fingerprint,"route":self.route.name,
          "implement_worker":self.route.implement_worker,"review_worker":self.route.review_worker,"gate":self.route.gate})
    }
}

impl Factory {
    pub fn assign(&self, name: &str, provider: Provider) -> Result<Assignment> {
        let route = self
            .routes
            .iter()
            .find(|r| r.name == name)
            .context("Unknown route. Inspect the project's factory first.")?;
        ensure!(
            route.implementer.is_none_or(|p| p == provider),
            "Route {name} requires a different implementer. Choose another route or review provider settings."
        );
        Ok(Assignment {
            name: self.name.clone(),
            fingerprint: self.fingerprint.clone(),
            route: route.clone(),
        })
    }

    pub fn summary(&self) -> serde_json::Value {
        let routes:Vec<_> = self.routes.iter().map(|r|serde_json::json!({
            "name":r.name,"implementer":r.implementer,"reviewer":r.reviewer,
            "implement_worker":r.implement_worker,"review_worker":r.review_worker,"gate":r.gate
        })).collect();
        let suites: Vec<_> = self
            .suites
            .iter()
            .map(|(id, s)| {
                serde_json::json!({"suite":id,"name":s.name,
            "variants":s.variants.iter().map(|v|&v.name).collect::<Vec<_>>(),
            "cases":s.cases.iter().map(|c|&c.id).collect::<Vec<_>>()})
            })
            .collect();
        serde_json::json!({"schema_version":self.schema_version,"name":self.name,"fingerprint":self.fingerprint,"repository":self.repository,"routes":routes,"suites":suites})
    }
}

impl crate::Store {
    pub fn set_factory(
        &self,
        root: &Path,
        factory: Option<Factory>,
        previous: Option<&str>,
    ) -> Result<()> {
        let root = crate::worktree::root(root)?;
        self.update(|s| {
            ensure!(
                s.projects.iter().any(|p| p.root == root),
                "Register this repository with shiftkiln init first"
            );
            let current = s.factories.get(&root).map_or("", |f| &*f.fingerprint);
            ensure!(
                previous.is_none_or(|p| p == current),
                "The active factory changed. Inspect it before replacing it."
            );
            if let Some(factory) = factory {
                s.factories.insert(root, factory);
            } else {
                ensure!(
                    s.factories.remove(&root).is_some(),
                    "No active factory for this project"
                );
            }
            Ok(())
        })
    }
    pub fn factory(&self, root: &Path) -> Result<Factory> {
        self.read()?
            .factories
            .remove(&crate::worktree::root(root)?)
            .context("Import a factory for this project first")
    }
}
