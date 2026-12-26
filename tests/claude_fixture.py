#!/usr/bin/env python3
"""Offline Claude Code stand-in. Every response uses a fictional account."""
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import sys
import time

root = Path(__file__).resolve().parent
args = sys.argv[1:]

def note(name):
    with (root / 'calls').open('a') as out:
        print(name, file=out)

def setting(key, default=""):
    path = root / ('claude_' + key)
    return path.read_text().strip() if path.is_file() else default

def send(result, code=0):
    print(json.dumps(result), flush=True)
    sys.exit(code)

def reset(key, seconds, short=False):
    raw = setting(key, str(int(time.time()) + seconds))
    if raw == "none":
        return ""
    if not raw.isdigit():
        return " · resets " + raw
    at = datetime.fromtimestamp(int(raw), tz=timezone.utc)
    clock = at.strftime("%I:%M%p").lower().lstrip("0")
    date = "" if short else f"{at.strftime('%b')} {at.day} at "
    return f" · resets {date}{clock} (UTC)"

assert not set(os.environ).intersection({
    'ANTHROPIC_API_KEY', 'ANTHROPIC_BASE_URL', 'ANTHROPIC_AUTH_TOKEN',
    'CLAUDE_CODE_OAUTH_TOKEN', 'CLAUDE_CODE_USE_BEDROCK', 'OPENAI_API_KEY',
    'CODEX_HOME', 'GITHUB_TOKEN', 'CLAUDE_AGENT_SDK_VERSION',
})
mode = setting('mode', 'ok')
if args == ['auth', 'status', '--json']:
    note('claude-auth')
    send({'loggedIn': True, 'authMethod': setting('auth', 'claude.ai'),
          'subscriptionType': setting('plan', 'pro'), 'apiProvider': 'firstParty',
          'email': 'private-account@example.com', 'orgId': 'private-org'})

assert '--print' in args or '-p' in args
for flag in ['--restricted', '--safe-mode', '--no-session-persistence', '--strict-mcp-config', '--no-chrome']:
    assert flag in args, flag
assert args[args.index('--output-format')+1] == 'json'
assert args[args.index('--permission-mode')+1] == 'dontAsk'
assert args[args.index('--permission-prompts')+1] == 'none'
assert json.loads(args[args.index('--mcp-config')+1]) == {'mcpServers': {}}
tools = args[args.index('--tools')+1]
if args[-1] == '/usage':
    assert tools == ''
    note('claude-usage')
    info = [
        "You are currently using your subscription to power your Claude Code usage",
        "Current session: " + setting('used','11') + "% used" + reset('reset', 7200, True),
        "Current week (all models): " + setting('week','27') + "% used" + reset('week_reset', 4 * 86400),
    ]
    if mode == 'elapsed':
        info[1] = info[1].replace(" · resets ", " · 3h of 5h · resets ")
        info[2] = info[2].replace(" · resets ", " · day 3 of 7 · resets ")
    if mode == 'missing_week':
        info.pop()
    if mode == 'credits':
        info[0] = 'You are currently using usage credits'
    if mode == 'slow_usage':
        (root / 'sampled').touch()
        deadline = time.monotonic() + 10
        while (root / 'wait').exists() and time.monotonic() < deadline:
            time.sleep(.03)
    send({'type':'result','subtype':'success','is_error':False,
          'num_turns':1 if mode == 'model' else 0,
          'local_command':'usage','duration_api_ms':0,
          'total_cost_usd':1 if mode == 'charged' else 0,
          'modelUsage':{},'result':'\n'.join(info)})
if tools == "":
    note("claude-foreman")
    assert args[args.index('--model')+1] == 'haiku'
    assert '--allowedTools' not in args
    assert not list(Path.cwd().iterdir())
    prompt = sys.stdin.read()
    assert 'Status?' in prompt and 'Status snapshot' in prompt
    assert 'fixture task' not in prompt and 'private-project-marker' not in prompt
    send({'type':'result','subtype':'success','num_turns':1,'is_error':False,
          'modelUsage':{},'stop_reason':'end_turn','permission_denials':[],
          'result':"Task 1 is working."})
if args[args.index('--model') + 1] == 'haiku':
    note("claude-research")
    assert tools == "Read,Glob,Grep"
    assert args[args.index('--allowedTools') + 1] == tools
    prompt = sys.stdin.read()
    assert "5 min maximum" in prompt and "fixture task" in prompt
    assert "SELF_REVIEW:" not in prompt
    send({'type':'result','subtype':'success','num_turns':1,'is_error':False,
          'modelUsage':{},'stop_reason':'end_turn','permission_denials':[],
          'result':"Look in README for the green row" + "a" * 3000 + "end-of-long-report"})
if tools == "Read,Glob,Grep":
    note("claude-review")
    assert args[args.index('--model')+1] == 'sonnet'
    assert args[args.index('--allowedTools')+1] == tools
    prompt = sys.stdin.read()
    assert 'fixture task' in prompt and 'fixture task' not in ' '.join(args)
    assert "diff --git a/example.txt b/example.txt" in prompt and "+green" in prompt
    assert "private-check-marker" not in prompt
    assert "verdict" in prompt and "approve" in prompt
    schema = json.loads(args[args.index('--json-schema')+1])
    assert set(schema['required']) == {'verdict', 'summary'}
    reply = '{"verdict":"approve","summary":"Checked the green row."}'
    if mode == "review_findings":
        reply = '{"verdict":"revise","summary":"Missing second row."}'
    if mode == "review_question":
        reply = json.dumps({"verdict":"blocked","summary":"QUESTION: A or B?\nPrefer B.\n```html\n<h1>Choices</h1>\n```"})
    if mode == "review_drift":
        Path("example.txt").write_text("unexpected")
    from_tool = mode.startswith("review_tool") or mode in ("review_question", "review_findings")
    stop = "tool_use" if from_tool else "end_turn"
    if mode == "review_truncated":
        stop = "max_tokens"
    verdict = None if mode in ("bad_review", "review_tool_missing") else json.loads(reply)
    if mode == "review_tool_invalid":
        verdict = {"verdict":"approve", "summary":""}
    send({'type':'result','subtype':'success','num_turns':2,'is_error':False,
          'modelUsage':{},'stop_reason':stop,
          'permission_denials':['Read'] if mode == 'review_tool_denied' else [],
          'result':'Looks good!', 'structured_output':verdict},
         1 if mode == 'review_tool_exit' else 0)
note('claude-implement')
allowed = {"Read", "Glob", "Grep", "Edit", "Write"}
assert set(tools.split(',')) == allowed
assert set(args[args.index('--allowedTools')+1].split(',')) == allowed
assert args[args.index('--model')+1] == 'sonnet'
prompt = sys.stdin.read()
assert f"file tools only ({tools})" in prompt
if (root / 'capture').exists():
    (root / ('claude' + '-' + 'implementation' + '.txt')).write_text(prompt)
assert "fixture task" in prompt and "fixture task" not in " ".join(args)
assert "private-check-marker" not in prompt
if mode == 'wait':
    deadline = time.monotonic()+12
    while (root/'wait').exists() and time.monotonic() < deadline:
        time.sleep(.03)
if mode in ('hard', 'unconfirmed'):
    if mode == 'hard':
        (root / 'claude_used').write_text('100')
    send({'type':'result', 'subtype':'success', 'is_error':True,
          'api_error_status':429 if mode == 'hard' else None,
          'result':"Quota refused" if mode == 'hard' else "You've hit your limit"}, 1)
if mode == 'malformed':
    print('private-invalid-output')
    sys.exit(1)
target = Path('example.txt')
if mode == 'review_repair' and target.exists():
    assert 'Review findings' in prompt
if mode == 'no_edits':
    pass
elif mode == 'fail_once' and not target.exists():
    target.write_text('red')
else:
    if mode == 'fail_once':
        assert 'Quick check failed' in prompt and 'file tools only' in prompt
        assert 'Reproduce the failure locally' not in prompt
    with target.open("a") as out:
        out.write("green\n")
usage = {}
if setting("tokens") == "yes":
    usage = {
        "private-model-1":{"inputTokens":8, "outputTokens":5, "cacheReadInputTokens":12, "cacheCreationInputTokens":10},
        "private-model-2":{"inputTokens":3, "outputTokens":7, "cacheReadInputTokens":2, "cacheCreationInputTokens":0},
    }
if setting("tokens") == "bad":
    usage = {"private-model-1":{"inputTokens":-42, "outputTokens":10}}
replies = {
    'blocked': 'BLOCKED\nNeed the target platform.',
    'host_check': "BLOCKED\nI couldn't verify the change because I can't run commands.\n\n"
                  "**Changes**\n- Adjusted " + 'the \x60widget\x60. ' * 220 + "\n  - **Check** the last item.",
    'design': 'BLOCKED\nQUESTION: A or B?\nPrefer B.\n```html\n<h1>Choices</h1>\n```',
    'decision': 'BLOCKED\nQUESTION: **Which theme** should ship?\n\n- Light\n- Dark',
    'tool_error': 'BLOCKED\nTECHNICAL: The input folder is read-only.',
    'host_request': 'BLOCKED\nCHECKS: Check that the preview has the correct angle.',
    'no_edits': 'BLOCKED\nCHECKS: Check the new preview.',
}
answer = replies.get(mode, 'Implemented with the Claude Code CLI')
if "SELF_REVIEW:" in prompt and mode != 'missing_review' and not answer.startswith("BLOCKED"):
    answer = 'SELF_REVIEW: Re-read the example and checked the green row.\n' + answer
send({'type':'result', 'subtype':'success','num_turns':2,'is_error':False,
      'modelUsage':usage,
      'stop_reason':{'incomplete':'max_tokens','tool_use':'tool_use'}.get(mode, 'end_turn'),
      'structured_output':{'verdict':'approve','summary':'Wrong role.'} if mode == 'tool_use' else None,
      'permission_denials':(['private-denial'] if mode == 'denied' else
                            None if mode == 'missing_report' else []),
      'result':answer})
