use super::emit;
use anyhow::{Result, ensure};
use clap::{Args, Subcommand};
use shiftkiln::{
    Store,
    memory::{Hit, Record, SOURCE_BYTES},
};
use std::{
    io::{self, Read},
    path::PathBuf,
};

#[derive(Args)]
pub struct Sources {
    /// Registered project. Required if several are connected.
    #[arg(long, global = true)]
    repo: Option<PathBuf>,
    #[command(subcommand)]
    command: SourceAction,
}

#[derive(Args)]
struct Page {
    #[arg(long, default_value_t = 20)]
    limit: usize,
    #[arg(long, default_value_t = 0)]
    offset: usize,
}

#[derive(Subcommand)]
enum SourceAction {
    /// Save the exact original text, with its stable source reference.
    Add {
        title: String,
        #[arg(long)]
        source: String,
        /// Use - to read private text from stdin.
        #[arg(long)]
        text: String,
    },
    /// Keep a task's original title, context and acceptance criteria as a local source.
    Capture { task: u64 },
    /// Show recent records first.
    List(Page),
    /// Find every word, ordered by relevance.
    Search {
        words: String,
        #[command(flatten)]
        page: Page,
    },
    /// Read one full record by ID.
    Read {
        id: i64,
        /// Include up to ten neighbouring original sources on either side.
        #[arg(long)]
        around: Option<usize>,
    },
}

fn body(value: String, max: usize) -> Result<String> {
    if value != "-" {
        return Ok(value);
    }
    let mut text = String::new();
    io::stdin()
        .take((max + 1) as u64)
        .read_to_string(&mut text)?;
    ensure!(text.len() <= max, "Text exceeds {max} bytes");
    Ok(text)
}

fn print_hits(json: bool, hits: Vec<Hit>) -> Result<()> {
    let lines = hits
        .iter()
        .map(|h| {
            format!(
                "#{}  {}  [{}]\n    {}",
                h.id,
                h.title,
                h.label(),
                h.snippet.replace(['\n', '\r'], " ")
            )
        })
        .collect::<Vec<_>>();
    emit(
        json,
        &hits,
        if lines.is_empty() {
            "No records found.".into()
        } else {
            lines.join("\n")
        },
    )
}

fn render_record(record: &Record) -> String {
    let hit = &record.hit;
    let mut lines = vec![format!("#{}  {}  [{}]", hit.id, hit.title, hit.label())];
    if let Some(id) = hit.previous {
        lines.push(format!("Replaces #{id}"));
    }
    if let Some(id) = hit.replaced_by {
        lines.push(format!("Replaced by #{id}"));
    }
    for (label, ids) in [("Sources", &record.sources), ("Cited by", &record.cited_by)] {
        if !ids.is_empty() {
            lines.push(format!(
                "{label}  {}",
                ids.iter()
                    .map(|id| format!("#{id}"))
                    .collect::<Vec<_>>()
                    .join("  ")
            ));
        }
    }
    lines.push(format!("\n{}", record.text));
    lines.join("\n")
}

fn print_record(json: bool, record: Record) -> Result<()> {
    emit(json, &record, render_record(&record))
}

impl Sources {
    pub fn run(self, store: &Store, json: bool) -> Result<()> {
        let memory = if matches!(
            &self.command,
            SourceAction::Add { .. } | SourceAction::Capture { .. }
        ) {
            store.memory(self.repo.as_deref())?
        } else {
            store.inspect_memory(self.repo.as_deref())?
        };
        match self.command {
            SourceAction::Add {
                title,
                source,
                text,
            } => {
                let entry = memory.add(&title, &body(text, SOURCE_BYTES)?, &source)?;
                emit(
                    json,
                    &entry.hit,
                    format!("Saved #{}  {}", entry.hit.id, entry.hit.title),
                )
            }
            SourceAction::Capture { task } => {
                let entry = memory.capture(store.read()?.task(task)?)?;
                emit(
                    json,
                    &entry.hit,
                    format!("Saved #{}  {}", entry.hit.id, entry.hit.title),
                )
            }
            SourceAction::List(page) => {
                print_hits(json, memory.search("", page.limit, page.offset)?)
            }
            SourceAction::Search { words, page } => {
                ensure!(!words.trim().is_empty(), "Enter a word to search");
                print_hits(json, memory.search(&words, page.limit, page.offset)?)
            }
            SourceAction::Read { id, around: None } => print_record(json, memory.read(id)?),
            SourceAction::Read {
                id,
                around: Some(n),
            } => {
                let window = memory.around(id, n)?;
                let text = window
                    .before
                    .iter()
                    .chain([&window.record])
                    .chain(&window.after)
                    .map(render_record)
                    .collect::<Vec<_>>()
                    .join("\n\n");
                emit(json, &window, text)
            }
        }
    }
}

#[derive(Args)]
pub struct Specs {
    /// Registered project. Required if several are connected.
    #[arg(long, global = true)]
    repo: Option<PathBuf>,
    #[command(subcommand)]
    command: SpecAction,
}

#[derive(Subcommand)]
enum SpecAction {
    /// List only current requirements and their revision IDs.
    List,
    /// Print all current requirements with citation IDs. Excludes private originals.
    Export,
    /// Read the current version with links to the original evidence.
    Show { key: String },
    /// Show past and current versions, newest first.
    History { key: String },
    /// Create or deliberately replace a spec. The old version stays readable.
    Set {
        key: String,
        #[arg(long)]
        title: String,
        /// Use - to read from stdin.
        #[arg(long)]
        text: String,
        /// Cite a record from memory add. Repeat for more evidence.
        #[arg(long = "source", required = true)]
        sources: Vec<i64>,
        /// Required for an existing key. Use the latest revision ID.
        #[arg(long)]
        replaces: Option<i64>,
    },
    /// Stop using a rule. Its history and any queued tasks remain intact.
    Retire {
        key: String,
        #[arg(long)]
        replaces: i64,
        #[arg(long)]
        reason: String,
    },
}

impl Specs {
    pub fn run(self, store: &Store, json: bool) -> Result<()> {
        let memory = if matches!(
            &self.command,
            SpecAction::Set { .. } | SpecAction::Retire { .. }
        ) {
            store.memory(self.repo.as_deref())?
        } else {
            store.inspect_memory(self.repo.as_deref())?
        };
        let record = match self.command {
            SpecAction::List => return print_hits(json, memory.specs(None)?),
            SpecAction::History { key } => return print_hits(json, memory.specs(Some(&key))?),
            SpecAction::Export => {
                let specs = memory.current_specs()?;
                let text = specs
                    .iter()
                    .map(render_record)
                    .collect::<Vec<_>>()
                    .join("\n\n");
                return emit(json, &specs, text);
            }
            SpecAction::Show { key } => memory.current(&key)?,
            SpecAction::Set {
                key,
                title,
                text,
                sources,
                replaces,
            } => memory.set(
                &key,
                &title,
                &body(text, shiftkiln::memory::SPEC_BYTES)?,
                &sources,
                replaces,
            )?,
            SpecAction::Retire {
                key,
                replaces,
                reason,
            } => memory.retire(&key, replaces, &reason)?,
        };
        print_record(json, record)
    }
}
