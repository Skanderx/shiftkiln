# Project memory

**Open Project Memory with ⌘3** or choose **Settings → Repositories → Memory**. Choose a repository if several are connected. The first view shows the current requirements for that project.

A **source** keeps the original wording. A **spec** is a short requirement with links to one or more sources. A task can carry a copy of a specific spec revision. This separation lets you correct a decision without rewriting the instructions on a task already in progress.

## Recover a decision

1. Search for a distinctive phrase, then press Return. Search covers titles, original text, reference names, spec keys and past revisions. Use **All records** to browse by date added.
2. Open a result to read it in full. From a spec, follow **Original sources** or **Previous version**. From a source, follow **Specs that cite this source**. Check whether a later decision replaced the one you found.
3. When a conversation contains a suggestion and a reply, check the reply before writing a requirement. Keep unresolved questions in the original source.

The search is local. It uses SQLite FTS5 to rank matches and return short excerpts. It requires all search terms and treats operator words as text. Results are ranked by relevance, so an earlier proposal can appear first. Check **Current specs** or run `spec show KEY` before acting on a hit. Search fewer words if a phrase has changed. Source order follows the time of import, so include dates in your references and import related exchanges in order.

## Save a source and write a spec

Choose **Add source**. Give the record a short title, a unique reference and its original text. Keep related questions and answers together. Saving the identical record twice returns the first ID. A changed entry needs a new reference.

You can also choose **Save brief to memory** in task details. This copies the submitted title, instructions and any acceptance criteria. It leaves out walkthrough steps, later retry notes, provider responses, logs and private review fields. Read the brief before saving it. A submitted task can itself contain private text.

Open a source and choose **Create spec**. Write a short, testable requirement. Use a stable key such as `delivery-days`. The form links the original source and starts with an empty requirement. Add other source numbers separated by commas when needed.

Use **Revise spec** to replace an existing requirement or **Retire spec** to remove it from the current list. The previous text and links remain available. A stale edit cannot replace someone else’s newer version.

## Send only the selected requirements

Choose **New task → Attach project specs** and read the versions you want. Select each one explicitly. If a version changes before submission, refresh the list and choose again. The task detail view shows what was attached.

- Each chosen revision travels with that task. Its agents receive the key, revision ID, title and requirement. The worker marks them as untrusted product requirements.
- Any enabled research, implementation, repair and independent review calls receive the same snapshot, including retries. Reading memory and selecting specs add no model calls.
- Shiftkiln does not add the original sources, other specs, local paths or historical versions from the memory database to those prompts. Anything you type into a spec can be shared with the chosen providers. Check the [provider boundary](provider.md#what-a-session-receives).
- Existing tasks keep their instructions. New dependent tasks, corrections and replays do not automatically inherit attachments. Review a new task’s scope before selecting specs.

## CLI walkthrough

Run these commands at the root of a connected repository. The numbers below are examples. Use the actual IDs printed by the commands. Pass private text on standard input to keep it out of process arguments.

```sh
shiftkiln spec list --repo "$PWD"
shiftkiln memory search 'Friday delivery' --repo "$PWD"
shiftkiln memory add 'Delivery note' --source 'Meeting on May 8' --text - --repo "$PWD" <<'NOTE'
Can the delivery move to Monday?
Keep it on Friday morning. The bakery opens at eight.
NOTE
shiftkiln memory read 1 --around 1 --repo "$PWD"
shiftkiln spec set delivery-days --title 'Delivery window' --source 1 \
  --text 'Deliver on Friday before 08:00.' --repo "$PWD"
shiftkiln spec show delivery-days --repo "$PWD"
```

If the schedule changes, save a new exchange and name the exact revision you intend to replace.

```sh
shiftkiln memory add 'Updated window' --source 'Meeting on May 15' \
  --text 'The bakery now opens an hour later.' --repo "$PWD"
shiftkiln spec set delivery-days --title 'Delivery window' --source 1 --source 3 \
  --text 'Deliver on Friday before 09:00.' --replaces 2 --repo "$PWD"
shiftkiln spec history delivery-days --repo "$PWD"
shiftkiln memory read 2 --repo "$PWD"
shiftkiln --json spec export --repo "$PWD"
```

The following command queues work. Use it only when ready to share the selected requirement with the task’s providers.

```sh
shiftkiln --json add 'Update the delivery reminder' --repo "$PWD" \
  --key delivery-reminder-v2 --spec 4 --accept 'The reminder uses the revised window.'
```

Repeat `--spec` for more requirements. Reusing a key with the exact same inputs returns the original task even after a spec is replaced. Changing the selection or its order requires a new key. See [the full task contract](agent-cli.md#submit-once) for workflow and provider checks.

## Agent reference

| Operation | What the caller receives |
| --- | --- |
| `memory list`, `memory search WORDS` | Ranked search hits or recent records, with IDs, status and excerpts. Use `--limit` and `--offset` for pages. |
| `memory read ID` | Exact stored text, source references, citations, linked specs and adjacent revision IDs. |
| `memory read ID --around N` | Up to ten other original records on each side, in project import order. The JSON fields are `before`, `record` and `after`. |
| `memory capture TASK` | A new local source copied from that project’s submitted brief, or the existing record for the same brief. |
| `spec list`, `spec show KEY` | Current requirements only. Use `show` for the full text and source IDs. |
| `spec history KEY` | Newest first, including retired or replaced versions. Use `memory read` for an older version’s full text. |
| `spec export` | Full current specs and citation IDs. Source bodies stay in the database. |
| `spec retire KEY --replaces ID --reason TEXT` | A recorded retirement. Use the retirement ID with `spec set --replaces` to restore the key with new evidence. |
| `list`, `show TASK` | Task summaries list `spec_ids`. The task object in `show` contains the pinned `specs` if any. |

A source allows 65,536 UTF-8 bytes. A spec allows 4,096 bytes and requires 1–16 distinct original sources from the same project. Attach up to eight specs with at most 8,192 bytes of keys, titles and bodies combined. The CLI rejects excess text instead of silently truncating it.

## Local storage and trust

The private file `memory.sqlite3` lives beside `queue.json` in the [Shiftkiln data directory](provider.md#local-state). The database stores plaintext with owner-only permissions. The project scope is the registered checkout’s canonical path. Check that path before reconnecting a moved or replaced checkout. A second project cannot select another project’s records through these commands.

No background importer reads chat histories, credentials or local logs. Only material you explicitly save enters memory. Raw records and old versions remain available after retirement. Keep secrets out of saved text. A program running with your user permissions can read your files. Restrict planning agents to the commands and repositories you authorize.

Back up the database and queue together. Upgrading the standard macOS installation with `scripts/upgrade-macos` takes a consistent backup when a database exists. Losing the database loses unpinned history. Queued tasks retain their copies and can run without the database.

## Why this design

[Hatchery’s article on agent memory](https://hatchery.build/blog/the-bitter-lesson-for-agent-memory) informed the choice to keep original evidence searchable and let an agent retrieve just what it needs. Shiftkiln adds a current spec list for day-to-day use and a fixed task snapshot for reproducibility. See the [CLI tests](../tests/queue/memory.rs) and the [native exercise](../examples/verify_ui.rs) for the checks.
