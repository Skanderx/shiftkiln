#!/usr/bin/env python3
"""Offline, deterministic child process. The test owns the executable and its directory."""
import json
import os
from pathlib import Path
import sys
import time

root = Path(__file__).resolve().parent

def send(data):
    print(json.dumps(data), flush=True)

def setting(name, default=""):
    path = root / name
    return path.read_text().strip() if path.exists() else default

def note(event):
    with (root / "calls").open("a") as f:
        print(event, file=f)

def wait_for_test():
    deadline = time.monotonic() + 10
    while (root / "wait").exists() and time.monotonic() < deadline:
        time.sleep(.03)

assert not {"OPENAI_API_KEY", "CODEX_API_KEY", "OPENAI_BASE_URL", "GITHUB_TOKEN"}.intersection(os.environ)
if sys.argv[1] == "app-server":
    note("usage")
    for line in sys.stdin:
        request = json.loads(line)
        method = request["method"]
        if method == "initialize":
            result = {"userAgent":"codex"}
        elif method == "initialized":
            send({"method":"account/updated","params":{"authMode":"chatgpt","planType":setting("plan","plus")}})
            continue
        elif method == "account/read":
            assert request["params"]["refreshToken"] is False
            result = {"requiresOpenaiAuth":True,"account":{"type":setting("account","chatgpt"),"planType":setting("plan","plus")}}
        elif method == "account/rateLimits/read":
            if setting("pause_at") == "usage":
                wait_for_test()
            primary = {"usedPercent":int(setting("used","4")),"windowDurationMins":300,
                       "resetsAt":int(setting("reset",str(int(time.time())+7200)))}
            secondary = {"usedPercent":int(setting("week","30")),"windowDurationMins":10080,
                         "resetsAt":int(time.time())+604800}
            result = {"ordinaryUsageAllowed":True,"rateLimits":{"limitId":"codex","primary":primary,"secondary":secondary}}
            if setting("mode") == "no_meters":
                result = {}
        else:
            raise AssertionError("Unexpected request")
        send({"id":request["id"],"result":result})
    sys.exit(0)

assert sys.argv[1] == "exec" and sys.argv[-1] == "-"
assert "--ephemeral" in sys.argv and "--json" in sys.argv
assert "--dangerously-bypass-approvals-and-sandbox" not in sys.argv
role = sys.argv[sys.argv.index("--sandbox")+1]
prompt = sys.stdin.read()
if "--skip-git-repo-check" in sys.argv:
    note("foreman")
    assert role == "read-only" and not list(Path.cwd().iterdir())
    assert "private-project-marker" not in prompt and "fixture task" not in prompt
    assert "Status snapshot" in prompt and "How is task 1 doing?" in prompt
    assert sys.argv[sys.argv.index("--model") + 1] == "gpt-6-luna"
    for tool in ["shell_tool", "unified_exec", "computer_use", "view_image", "image_generation", "multi_agent_v2"]:
        assert sys.argv[sys.argv.index(tool) - 1] == "--disable"
    send({"type":"turn.started"})
    send({"type":"item.completed","item":{"type":"agent_message","text":"Task 1 is waiting."}})
    send({"type":"turn.completed","usage":{"input_tokens":200,"output_tokens":5}})
    sys.exit(0)
if (root / 'capture').exists():
    (root / ('codex' + '-' + role + '.txt')).write_text(prompt)
assert prompt.count("fixture task") == 1
assert "private-check-marker" not in prompt
send({"type":"thread.started","thread_id":"local"})
send({"type":"turn.started"})
mode = setting("mode")
if role == "workspace-write":
    note("implement")
    assert "Do not call MCP tools" in prompt
    if setting("pause_at") == "implement":
        wait_for_test()
    if mode == "hard":
        (root / "used").write_text("100")
        send({"type":"turn.failed","error":{"message":"You've hit your usage limit."}})
        sys.exit(1)
    if mode == "crash":
        sys.exit(9)
    target = Path("example.txt")
    if mode == "fail_once" and "check failed" not in prompt.lower():
        target.write_text("red")
    elif mode == "fail_check":
        target.write_text("red")
    elif mode != "noop":
        with target.open("a") as out:
            out.write("green\n")
    if mode in ("docs", "large_docs", "executable_docs", "binary_docs"):
        (Path("README.md")).write_text("green\n" * (100 if mode == "large_docs" else 1))
        Path("docs").mkdir()
        target.rename("docs/example.md")
        if mode == "executable_docs":
            Path("README.md").chmod(0o755)
        elif mode == "binary_docs":
            Path("README.md").write_bytes(b"green\x00")
    if mode in ("wait_review", "large_review", "binary_review"):
        if mode == "large_review":
            Path("second.txt").write_text("unusually big patch\n" * 16000)
        if mode == "binary_review":
            Path("data.bin").write_bytes(b"green\x00red")
        (root / "used").write_text("85")
    answer = "BLOCKED\nChoose a platform." if mode == "blocked" else "Implemented the example"
    if mode == "late_blocker":
        answer = "**BLOCKED**\nQUESTION: Which row should be green?"
    if mode == "suggest":
        assert "TRY:" in prompt
        answer = "Implemented the example\nTRY: Select the green row → it stays highlighted\nTRY: touch should-never-run"
    if "SELF_REVIEW:" in prompt and mode != "missing_review" and not answer.startswith("BLOCKED"):
        answer = "SELF_REVIEW: Re-read the example and checked the green row.\n" + answer
elif role == "read-only" and "--model" in sys.argv:
    note("research")
    if (root / "capture").exists():
        (root / "scan.txt").write_text(prompt)
    assert sys.argv[sys.argv.index("--model") + 1] == "gpt-6-luna"
    assert "5 min maximum" in prompt and "SELF_REVIEW:" not in prompt
    assert "--output-schema" not in sys.argv
    if mode == "no_light_model":
        sys.exit(2)
    if mode == "research_drift":
        Path("README").write_text("drift")
    if mode == "wait_after_research":
        (root / "used").write_text("95")
    answer = "Look in README for the green row" + "a" * 3000 + "end-of-long-report"
elif role == "read-only":
    note("review")
    assert "built-in shell for read-only inspection" in prompt
    assert "git diff --cached --no-ext-diff --no-textconv HEAD" in prompt
    assert "Do not call MCP tools, apply patches or modify files" in prompt
    assert "--output-schema" in sys.argv
    assert (Path("docs/example.md") if Path("docs/example.md").exists() else Path("example.txt")).read_text().endswith("green\n")
    if mode == "hard_review":
        (root / "used").write_text("100")
        send({"type":"turn.failed","error":{"message":"You've hit your usage limit."}})
        sys.exit(1)
    if mode in ("review_mcp", "review_patch"):
        kind = "mcp_tool_call" if mode == "review_mcp" else "file_change"
        send({"type":"item.updated","item":{"type":kind,"name":"private-tool","input":"private-input"}})
    if mode == "review_edit":
        Path("example.txt").write_text("drift")
    if mode == "revise_once":
        (root / "mode").write_text("ok")
        assert "Implemented with the Claude Code CLI" in prompt
    answer = json.dumps({"verdict":"revise" if mode in ("revise", "revise_once") else "approve","summary":"Review findings"})
    if mode == "review_blocked":
        answer = json.dumps({"verdict":"blocked","summary":"Missing a policy decision."})
    if mode == "malformed":
        answer = "approved"
    if mode == "array_review":
        answer = '["approve","ok"]'
else:
    raise AssertionError("Unexpected permission mode")
send({"type":"item.completed","item":{"type":"agent_message","phase":"final_answer","text":answer}})
usage = {}
if setting("tokens") == "yes":
    usage = {"input_tokens":210, "cached_input_tokens":90, "output_tokens":42, "reasoning_output_tokens":13}
if setting("tokens") == "bad":
    usage = {"input_tokens":210, "output_tokens":"unavailable"}
send({"type":"turn.completed","usage":usage})
