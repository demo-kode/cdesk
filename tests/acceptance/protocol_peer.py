"""Deterministic CLI stand-in. Performs repository operations through the packaged MCP server."""

import sys
import os
import json
import subprocess
from pathlib import Path

args = sys.argv[1:]
sys.stderr = open(os.environ["TEST_LOG"], "a", encoding="utf8")

if args in (["auth", "status"], ["login", "status"]):
    sys.exit(0)


def emit(obj):
    print(json.dumps(obj), flush=True)


def result(prompt):
    if "caveman style" in prompt:
        return json.dumps(
            {"changes": [{"repo": "hello", "part": "edit greeting", "bullets": ["Edit greeting"]}]}
        )
    assert "clean room" in prompt and "CDESK_PLAN" in os.environ
    assert Path(os.environ["CDESK_PLAN"]).parent.resolve() == Path.cwd().resolve()
    (catalog,) = Path(os.environ["CDESK_PLAN"]).parent.parent.glob("catalog-*.json")
    assert catalog.name in " ".join(args) and "_repo_tools" in " ".join(args)
    events = [
        {
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {"protocolVersion": "2025-06-18"},
        },
        {
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {"name": "list_repositories", "arguments": {}},
        },
        {
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {"name": "use_repositories", "arguments": {"ids": ["hello"]}},
        },
    ]
    out = subprocess.check_output(
        [os.environ["TEST_APP"], "_repo_tools", str(catalog)],
        input="".join(json.dumps(e) + "\n" for e in events),
        text=True,
    )
    responses = list(map(json.loads, out.splitlines()))
    assert list(json.loads(responses[1]["result"]["content"][0]["text"])) == ["hello"]
    assert json.loads(responses[2]["result"]["content"][0]["text"]) == ["hello"]
    edit = Path("hello/README.md")
    assert edit.read_text() == "Initial line\n"
    edit.write_text("Hello from cdesk\n")
    return "WORKTREE READY"


for line in sys.stdin:
    v = json.loads(line)
    if v.get("type") == "control_request":
        emit(
            {
                "response": {
                    "request_id": "catalog",
                    "response": {"models": [{"value": "test-claude"}]},
                }
            }
        )
    elif v.get("type") == "user":
        emit(
            {
                "type": "system",
                "subtype": "init",
                "session_id": "test-session",
                "model": "test-claude",
            }
        )
        msg = result(str(v["message"]["content"]))
        emit(
            {
                "type": "assistant",
                "message": {
                    "usage": {"input_tokens": 10, "output_tokens": 2},
                    "content": [{"type": "text", "text": msg}],
                },
            }
        )
        emit({"type": "result", "result": msg, "usage": {"input_tokens": 10, "output_tokens": 2}})
    elif "id" in v:
        method = v.get("method")
        response = {
            "initialize": {},
            "config/read": {"config": {"model": "test-codex", "model_reasoning_effort": "high"}},
            "model/list": {
                "data": [
                    {
                        "model": "test-codex",
                        "isDefault": True,
                        "defaultReasoningEffort": "high",
                        "supportedReasoningEfforts": [{"reasoningEffort": "high"}],
                    }
                ]
            },
            "turn/start": {"turn": {"id": "test-turn"}},
            "thread/start": {
                "thread": {"id": "test-thread"},
                "model": "test-codex",
                "reasoningEffort": "high",
            },
        }.get(method, {})
        emit({"id": v["id"], "result": response})
        if method == "turn/start":
            msg = result(str(v["params"]["input"]))
            emit(
                {
                    "method": "item/completed",
                    "params": {"item": {"type": "agentMessage", "text": msg}},
                }
            )
            emit({"method": "turn/completed", "params": {"turn": {"status": "completed"}}})
