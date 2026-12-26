use super::emit;
use anyhow::Result;
use serde_json::{Value, json};
use shiftkiln::{MainHistory, Provider, State, StepPlan, Store, UsageWait, local_time};

pub(super) fn explanation(info: &StepPlan) -> String {
    let mut line = format!(
        "      {} · {}",
        info.reason.replace('_', " "),
        info.resource
    );
    if let Some(provider) = info.provider {
        line.push_str(&format!(" · {}", provider.label()));
    }
    if let Some(id) = info.first_blocker.or(info.related) {
        line.push_str(&format!(" · inspect #{id}"));
    }
    if let Some(at) = info.next_at {
        let label = if info.reason == "provider_wait" {
            "next check "
        } else {
            ""
        };
        line.push_str(&format!(" · {label}{}", local_time(at)));
    }
    if !info.downstream.is_empty() {
        line.push_str(&format!(" · {} downstream", info.downstream.len()));
    }
    match &info.usage_wait {
        Some(UsageWait::Recheck) => line.push_str(" · awaiting fresh usage"),
        Some(UsageWait::Saved {
            checked_at,
            limit,
            windows,
            refresh,
        }) => {
            let checked = checked_at
                .map(local_time)
                .unwrap_or_else(|| "unknown".into());
            let rows = super::usage_rows(windows, "\n      ");
            line.push_str(&format!("\n      Saved usage · measured {checked} · {limit}% limit\n      {rows}\n      Refresh with {refresh}"));
        }
        None => {}
    }
    line
}

pub(super) fn capacity(s: &State, online: bool, at: i64, out: &mut String) -> Value {
    let running = s
        .running()
        .filter_map(|a| s.task(a.id).ok())
        .collect::<Vec<_>>();
    let slots = (if s.parallel { 2usize } else { 1 }).saturating_sub(s.running().count());
    let check = running
        .iter()
        .find(|t| t.resource() == "check")
        .map(|t| t.id);
    let git = running.iter().find(|t| t.resource() == "git").map(|t| t.id);
    let state = |id: Option<u64>| id.map_or_else(|| "free".to_string(), |id| format!("#{id}"));
    let open = s.schedule.as_ref().and_then(|hours| hours.next_open(at));
    out.push_str(&format!(
        "\nWorker {} · {slots} free slots · Checks {} · Git {}",
        if online { "online" } else { "offline" },
        state(check),
        state(git)
    ));
    let mut providers = json!({});
    for p in [Provider::Claude, Provider::Codex] {
        let busy = running
            .iter()
            .find(|t| t.provider() == Some(p))
            .map(|t| t.id);
        let (gate, until) = s.provider_admission(p, at);
        let label = if busy.is_some() {
            state(busy)
        } else {
            gate.replace('_', " ")
        };
        out.push_str(&format!(" · {} {label}", p.label()));
        providers[p.label().to_ascii_lowercase()] =
            json!({"busy":busy,"admission":gate,"next_at":until});
    }
    json!({"online":online,"free_slots":slots,"check_in_use_by":check,"git_in_use_by":git,
           "schedule_opens":open,"providers":providers})
}

pub(super) fn inbox(store: &Store, json: bool, all: bool) -> Result<()> {
    let s = store.read()?;
    let rows = s.decisions(&MainHistory::read(&s));
    let later = rows.iter().filter(|d| d.later).count();
    let count = rows.len() - later;
    let mut items = Vec::new();
    let mut lines = vec![format!("Needs you · {count}")];
    for d in rows.iter().filter(|d| all || !d.later) {
        let t = s.task(d.id)?;
        if d.later && items.len() == count {
            lines.push("Set aside and already in local main".into());
        }
        let mut line = format!("#{} · {} · {}", t.id, d.action.label(), t.title);
        if !d.downstream.is_empty() {
            line.push_str(&format!(" · {} downstream", d.downstream.len()));
        }
        if d.in_local_main {
            line.push_str(" · In local main");
        }
        if d.deferred {
            line.push_str(" · Deferred");
        }
        let question = t
            .blocker
            .as_ref()
            .filter(|_| t.needs_input())
            .and_then(|b| b.message().lines().next())
            .map(|s| {
                s.chars()
                    .filter(|c| !c.is_control())
                    .take(320)
                    .collect::<String>()
            });
        if let Some(text) = question.as_deref().or(t.review_focus()) {
            line.push_str(&format!("\n    {text}"));
        }
        if let Some(result) = s.last_local_check(t) {
            line.push_str(&format!("\n    {result}"));
        }
        lines.push(line);
        let mut item = serde_json::to_value(d)?;
        item["title"] = json!(t.title);
        item["question"] = json!(question);
        item["review_focus"] = json!(t.review_focus());
        item["project"] = json!(t.project.root);
        item["commit"] = json!(t.commit);
        item["last_check"] = json!(s.last_local_check(t));
        item["human_review"] = json!(t.finished_commit().ok().map(|_| t.human.status()));
        item["missing"] = json!(t.missing_proof());
        item["alert"] = json!(t.repeated_failure());
        items.push(item);
    }
    if !all && later > 0 {
        lines.push(format!("{later} optional reviews · shiftkiln inbox --all"));
    }
    emit(
        json,
        &json!({"count":count,"later":later,"items":items}),
        lines.join("\n"),
    )
}

pub(super) fn proof(store: &Store, json: bool, id: u64) -> Result<()> {
    let s = store.read()?;
    let t = s.task(id)?;
    let v = &t.verification;
    let mut lines = vec![
        format!("#{id} · {}", t.title),
        format!(
            "Tree {} · Commit {}",
            if t.tree.is_empty() {
                "pending"
            } else {
                &t.tree
            },
            t.commit.as_deref().unwrap_or("pending")
        ),
    ];
    let mut checks = Vec::new();
    if v.recent.is_empty()
        && let Some(earlier) = s.last_local_check(t)
    {
        lines.push(earlier);
    }
    for r in &v.recent {
        let folder = store.proof_dir(id, r);
        lines.push(format!(
            "{} · {}",
            r.summary(),
            folder
                .as_deref()
                .map_or_else(|| "No attachment".into(), |p| p.display().to_string())
        ));
        checks.push(json!({"phase":r.phase,"attempt":r.attempt,"at":r.at,"tree":r.tree,"elapsed_ms":r.elapsed_ms,
                        "result":r.outcome(),"exit":r.exit,"files":r.files,"folder":folder}));
    }
    let gaps = t.missing_proof();
    if !gaps.is_empty() {
        lines.push(format!(
            "Unconfirmed · {}",
            gaps.join(", ").replace('_', " ")
        ));
    }
    if let Some(reason) = t.repeated_failure() {
        lines.push(format!("Inspect · {}", reason.replace('_', " ")));
    }
    if !t.review.is_empty() {
        lines.push(format!("{} · {}", t.review_label(), t.review));
    }
    lines.push(format!("Check logs · {}", store.logs(id).display()));
    let guide = t.finished_commit().ok().map(|_| t.guide());
    if guide.is_some() {
        lines.push(format!("Try steps · shiftkiln review {id}"));
    }
    emit(
        json,
        &json!({"id":id,"tree":t.tree,"base":t.base,"commit":t.commit,"attempt":t.attempts,
        "stage":t.phase.stage(),"phase":t.phase,"checks":checks,"last_check":s.last_local_check(t),"logs":store.logs(id),"missing":gaps,"alert":t.repeated_failure(),
        "review_mode": t.review_mode(), "review_path": t.review_path(), "reviewer": s.reviewer_for(t, shiftkiln::now()),
        "risk":v.risk,"self_reviewed":v.self_reviewed,"independently_approved":v.reviewed,
        "review":t.review,"review_focus":t.review_focus(),"guide":guide,"implementation_ms":v.implementation_ms,
        "quick_ms":v.quick_ms,"full_ms":v.full_ms,"human_review":t.finished_commit().ok().map(|_| t.human.status())}),
        lines.join("\n"),
    )
}
