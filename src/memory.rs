//! Private, project-scoped sources and decisions. This file is independent of
//! the queue and the worker. Nothing here is sent when an agent starts.
use crate::{Store, now};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags, OptionalExtension, named_params};
use serde::Serialize;
use std::{
    fs::{self, OpenOptions},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    time::Duration,
};

pub const SPEC_BYTES: usize = 4096;
pub const SOURCE_BYTES: usize = 65_536;

#[derive(Clone, Debug, Serialize)]
pub struct Record {
    #[serde(flatten)]
    pub hit: Hit,
    pub text: String,
    pub sources: Vec<i64>,
    pub cited_by: Vec<i64>,
}

#[derive(Serialize)]
pub struct Window {
    pub before: Vec<Record>,
    pub record: Record,
    pub after: Vec<Record>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Hit {
    pub id: i64,
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub snippet: String,
    pub source: Option<String>,
    pub created_at: i64,
    pub key: Option<String>,
    pub previous: Option<i64>,
    pub replaced_by: Option<i64>,
    pub state: String,
}

impl Hit {
    fn from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: r.get("id")?,
            title: r.get("title")?,
            snippet: r.get("snippet")?,
            source: r.get("source")?,
            created_at: r.get("created_at")?,
            key: r.get("spec_key")?,
            previous: r.get("previous")?,
            replaced_by: r.get("replaced_by")?,
            state: r.get("state")?,
        })
    }

    pub fn label(&self) -> String {
        if let Some(source) = &self.source {
            return source.clone();
        }
        format!(
            "{} ({})",
            self.key.as_deref().unwrap_or_default(),
            self.state
        )
    }
}

const FIELDS: &str =
    "c.id,c.title,c.source,c.created_at,c.spec_key,c.previous,c.replaced_by,c.state";

pub struct Memory {
    root: PathBuf,
    db: Connection,
}

impl Store {
    /// Use the registered root, never a project name or the current task's
    /// working directory. This also works while a checkout is unavailable.
    pub fn memory(&self, repo: Option<&Path>) -> Result<Memory> {
        self.open_memory(repo, true)
    }

    /// Inspection never creates a file and uses a read-only SQLite connection.
    pub fn inspect_memory(&self, repo: Option<&Path>) -> Result<Memory> {
        self.open_memory(repo, false)
    }

    fn open_memory(&self, repo: Option<&Path>, write: bool) -> Result<Memory> {
        let state = self.read()?;
        let project = match repo {
            Some(path) => {
                let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
                state.projects.iter().find(|p| p.root == path)
            }
            None if state.projects.len() <= 1 => state.projects.first(),
            None => anyhow::bail!("Choose a repository with --repo"),
        }
        .context("Connect the repository with shiftkiln init first")?;
        Memory::open(self, &project.root, write)
    }
}

impl Memory {
    fn open(store: &Store, root: &Path, write: bool) -> Result<Self> {
        let path = store.home().join("memory.sqlite3");
        if !write && !path.try_exists()? {
            // Even a dangling link must fail closed.
            ensure!(
                fs::symlink_metadata(&path)
                    .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
                "Unexpected project memory file"
            );
            let db = Connection::open_in_memory()?;
            db.execute_batch(include_str!("memory.sql"))?;
            db.execute_batch("PRAGMA query_only=ON;")?;
            return Ok(Self {
                root: root.to_owned(),
                db,
            });
        }
        if write {
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path)
            {
                Ok(_) => (),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(e) => return Err(e.into()),
            }
        }
        let meta = fs::symlink_metadata(&path)?;
        ensure!(
            meta.is_file() && meta.nlink() == 1 && meta.permissions().mode() & 0o077 == 0,
            "Project memory needs a private file (mode 600) inside the Shiftkiln directory"
        );
        let mode = if write {
            OpenFlags::SQLITE_OPEN_READ_WRITE
        } else {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        };
        let db = Connection::open_with_flags(path, mode | OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
        db.busy_timeout(Duration::from_secs(2))?;
        db.execute_batch("PRAGMA temp_store=MEMORY; PRAGMA foreign_keys=ON;")?;
        let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        ensure!(
            version <= 1,
            "Use a newer Shiftkiln to open this project memory"
        );
        if version == 0 {
            ensure!(write, "Project memory is still initializing. Try again.");
            db.execute_batch(include_str!("memory.sql"))?;
        }
        Ok(Self {
            root: root.to_owned(),
            db,
        })
    }

    fn project(&self) -> &[u8] {
        self.root.as_os_str().as_encoded_bytes()
    }

    /// Import a verbatim exchange. Replaying the same import is harmless.
    pub fn add(&self, title: &str, text: &str, source: &str) -> Result<Record> {
        validate(title, text, SOURCE_BYTES)?;
        ensure!(
            !source.trim().is_empty()
                && source.len() <= 512
                && !source.chars().any(char::is_control),
            "Give the source a single-line reference of 1–512 bytes"
        );
        let tx = self.db.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO records(project,title,body,source,created_at) VALUES(?1,?2,?3,?4,?5)
                    ON CONFLICT DO NOTHING",
            (self.project(), title, text, source, now()),
        )?;
        let id = tx.query_row("SELECT id FROM records WHERE project=?1 AND source=?2 AND title=?3 AND body=?4",
            (self.project(), source, title, text), |r| r.get(0)).optional()?
            .context("That reference is already saved with different content. Use a new source reference.")?;
        tx.commit()?;
        self.read(id)
    }

    /// Explicit capture is deliberately narrower than serializing a Task.
    /// Retain the brief without check output, retry notes, guides or feedback.
    pub fn capture(&self, task: &crate::Task) -> Result<Record> {
        ensure!(
            task.project.root == self.root,
            "Choose a task from this project"
        );
        let mut text = task.prompt.clone();
        if let Some(acceptance) = &task.acceptance {
            text.push_str("\n\nAcceptance criteria\n");
            text.push_str(acceptance);
        }
        self.add(
            &task.title,
            &text,
            &format!("Shiftkiln task #{} at submission", task.id),
        )
    }

    pub fn read(&self, id: i64) -> Result<Record> {
        let (hit, text) = self
            .db
            .query_row(
                "SELECT *, '' AS snippet FROM catalog WHERE project=?1 AND id=?2",
                (self.project(), id),
                |r| Ok((Hit::from_row(r)?, r.get("body")?)),
            )
            .optional()?
            .context("No such record in this project")?;
        let sources = self
            .db
            .prepare("SELECT original FROM citations WHERE spec=?1 ORDER BY original")?
            .query_map([id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let cited_by = self
            .db
            .prepare("SELECT spec FROM citations WHERE original=?1 ORDER BY spec DESC")?
            .query_map([id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Record {
            hit,
            text,
            sources,
            cited_by,
        })
    }

    /// Neighbouring original sources in import order, skipping spec revisions.
    pub fn around(&self, id: i64, count: usize) -> Result<Window> {
        ensure!(
            (1..=10).contains(&count),
            "Choose 1–10 sources on either side"
        );
        let tx = self.db.unchecked_transaction()?;
        let record = self.read(id)?;
        ensure!(
            record.hit.source.is_some(),
            "Choose an original source for context"
        );
        let fetch = |query: &str| -> Result<Vec<Record>> {
            let mut stmt = tx.prepare(query)?;
            let rows = stmt.query_map((self.project(), id, count as i64), |r| r.get(0))?;
            rows.map(|row| self.read(row?)).collect()
        };
        let mut before = fetch(
            "SELECT id FROM records WHERE project=?1 AND source IS NOT NULL AND id < ?2 ORDER BY id DESC LIMIT ?3",
        )?;
        before.reverse();
        let after = fetch(
            "SELECT id FROM records WHERE project=?1 AND source IS NOT NULL AND id > ?2 ORDER BY id LIMIT ?3",
        )?;
        tx.commit()?;
        Ok(Window {
            before,
            record,
            after,
        })
    }

    /// Quote each word for FTS5. User input cannot supply columns, operators,
    /// wildcard expressions or executable SQL. No scan of unrelated text.
    pub fn search(&self, query: &str, limit: usize, offset: usize) -> Result<Vec<Hit>> {
        ensure!(
            (1..=100).contains(&limit) && offset <= 1_000_000,
            "Choose 1–100 results and an offset up to 1000000"
        );
        ensure!(query.len() <= 512, "Search up to 512 bytes");
        let words = query
            .split_whitespace()
            .filter(|s| s.chars().any(char::is_alphanumeric))
            .map(|word| format!("\"{}\"", word.replace('"', "\"\"")))
            .collect::<Vec<_>>();
        ensure!(
            query.trim().is_empty() || !words.is_empty(),
            "Enter a word to search"
        );
        let (excerpt, from, condition, order) = if words.is_empty() {
            (
                "substr(c.body,1,180)",
                "catalog c",
                ":query=''",
                "c.id DESC",
            )
        } else {
            (
                "substr(snippet(lookup,-1,'','','…',24),1,320)",
                "lookup JOIN catalog c ON c.id=lookup.rowid",
                "lookup MATCH :query",
                "rank, c.id DESC",
            )
        };
        let mut stmt = self.db.prepare(&format!(
            "SELECT {FIELDS},{excerpt} AS snippet
             FROM {from} WHERE c.project=:project AND {condition}
             ORDER BY {order} LIMIT :limit OFFSET :offset"
        ))?;
        let rows = stmt.query_map(
            named_params! {":project":self.project(), ":query": words.join(" AND "),
            ":limit":limit as i64, ":offset":offset as i64},
            Hit::from_row,
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

fn validate(title: &str, text: &str, max: usize) -> Result<()> {
    ensure!(
        !title.trim().is_empty() && title.len() <= 240 && !title.chars().any(char::is_control),
        "Use a single-line title of 1–240 bytes"
    );
    ensure!(
        crate::store::plain_text(text, max),
        "Use 1–{max} bytes of plain text"
    );
    Ok(())
}

impl Memory {
    /// Current specs, or a complete newest-first revision history for one key.
    pub fn specs(&self, history: Option<&str>) -> Result<Vec<Hit>> {
        let mut stmt = self.db.prepare(&format!(
            "SELECT {FIELDS},substr(c.body,1,180) AS snippet FROM catalog c
             WHERE project=?1 AND ((?2 IS NULL AND c.state='current') OR c.spec_key=?2)
             ORDER BY c.spec_key,c.id DESC"
        ))?;
        let rows = stmt.query_map((self.project(), history), Hit::from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// A consistent view even if another process is revising a spec.
    pub fn current_specs(&self) -> Result<Vec<Record>> {
        let tx = self.db.unchecked_transaction()?;
        let list = self
            .specs(None)?
            .into_iter()
            .map(|h| self.read(h.id))
            .collect::<Result<_>>()?;
        tx.commit()?;
        Ok(list)
    }

    pub fn current(&self, key: &str) -> Result<Record> {
        let id = self
            .db
            .query_row(
                "SELECT id FROM catalog WHERE project=?1 AND spec_key=?2 AND state='current'",
                (self.project(), key),
                |r| r.get(0),
            )
            .optional()?
            .context("No current spec with that key. Check spec history.")?;
        let record = self.read(id)?;
        ensure!(
            record.hit.state == "current",
            "This spec just changed. Read it again."
        );
        Ok(record)
    }

    pub fn set(
        &self,
        key: &str,
        title: &str,
        text: &str,
        sources: &[i64],
        replaces: Option<i64>,
    ) -> Result<Record> {
        ensure!(
            (1..=16).contains(&sources.len()),
            "Cite 1–16 original source IDs"
        );
        self.revise(key, Some(title), text, sources, replaces)
    }

    pub fn retire(&self, key: &str, replaces: i64, reason: &str) -> Result<Record> {
        self.revise(key, None, reason, &[], Some(replaces))
    }

    fn revise(
        &self,
        key: &str,
        title: Option<&str>,
        text: &str,
        sources: &[i64],
        replaces: Option<i64>,
    ) -> Result<Record> {
        ensure!(
            !key.is_empty()
                && key.len() <= 64
                && key.as_bytes()[0].is_ascii_alphanumeric()
                && key
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'),
            "Use a short key with lowercase letters, numbers and hyphens, such as gift-credit"
        );
        // Hold a reserved lock from the version check through the citation writes.
        let tx = rusqlite::Transaction::new_unchecked(
            &self.db,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let latest = tx
            .query_row(
                "SELECT id, title, state='current' FROM catalog
                 WHERE project=?1 AND spec_key=?2 AND replaced_by IS NULL",
                (self.project(), key),
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, bool>(2)?,
                    ))
                },
            )
            .optional()?;
        ensure!(
            latest.as_ref().map(|row| row.0) == replaces,
            "The spec has changed. Read spec history and use --replaces with its latest ID."
        );
        let retired = title.is_none();
        let title = match title {
            Some(title) => title.to_owned(),
            // A retired predecessor can be restored, but cannot be retired again.
            None => {
                latest
                    .filter(|(_, _, current)| *current)
                    .context("No current spec with that key. Check spec history.")?
                    .1
            }
        };
        validate(&title, text, SPEC_BYTES)?;
        tx.execute("INSERT INTO records(project,title,body,created_at,spec_key,previous,retired) VALUES(?1,?2,?3,?4,?5,?6,?7)",
            (self.project(),title,text,now(),key,replaces,retired))?;
        let id = tx.last_insert_rowid();
        for source in sources {
            let linked = tx.execute(
                "INSERT OR IGNORE INTO citations(spec,original)
                SELECT ?1,id FROM records WHERE id=?2 AND project=?3 AND source IS NOT NULL",
                (id, source, self.project()),
            )?;
            ensure!(
                linked == 1,
                "Cite distinct original records from this project"
            );
        }
        let record = self.read(id)?;
        tx.commit()?;
        Ok(record)
    }
}

/// The only memory data that crosses the queue and provider boundary.
#[derive(Clone, Debug, Serialize, serde::Deserialize)]
pub struct Snapshot {
    pub id: i64,
    pub key: String,
    pub title: String,
    pub text: String,
}

impl Memory {
    pub(crate) fn pin(store: &Store, root: &Path, ids: &[i64]) -> Result<Vec<Snapshot>> {
        ensure!(ids.len() <= 8, "Attach at most eight specs per task");
        let memory = Self::open(store, root, false)?;
        let tx = memory.db.unchecked_transaction()?;
        let mut result = Vec::new();
        let mut size = 0;
        for (idx, id) in ids.iter().enumerate() {
            ensure!(!ids[..idx].contains(id), "Select each spec once");
            let record = memory.read(*id)?;
            ensure!(
                record.hit.state == "current",
                "Spec #{id} is not current. Read spec list and choose again."
            );
            let key = record
                .hit
                .key
                .context("Attach a spec, never a raw source")?;
            size += key.len() + record.hit.title.len() + record.text.len();
            ensure!(
                size <= 8192,
                "Choose fewer or shorter specs (8192 bytes total)"
            );
            result.push(Snapshot {
                id: *id,
                key,
                title: record.hit.title,
                text: record.text,
            });
        }
        tx.commit()?;
        Ok(result)
    }
}
