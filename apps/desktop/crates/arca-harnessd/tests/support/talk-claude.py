#!/usr/bin/python3
"""A local Claude stream-json peer. The synthetic profile controls the auth response."""
import json
import os
import sys
from pathlib import Path

profile = Path(os.environ["CLAUDE_CONFIG_DIR"])
mode = (profile / "mode").read_text()
argv = sys.argv[1:]
if "--version" in argv:
    print("2.1.332")
    sys.exit()

def send(frame):
    print(json.dumps(frame), flush=True)

def record(text):
    with (profile / "requests").open("a") as log:
        print(json.dumps([os.getpid(), text]), file=log)

talk = "--system-prompt" in argv
if talk:
    assert "--tools=" in argv and "--strict-mcp-config" in argv
    assert "--permission-mode=dontAsk" in argv and "--disable-slash-commands" in argv
    assert argv[argv.index("--setting-sources") + 1] == ""
    assert "--no-session-persistence" in argv and "--include-partial-messages" in argv
    assert os.environ["ENABLE_CLAUDEAI_MCP_SERVERS"] == "false"
    assert os.environ["ANTHROPIC_BASE_URL"] == "https://api.anthropic.com"
    assert not os.environ.get("ANTHROPIC_API_KEY")

for line in sys.stdin:
    frame = json.loads(line)
    if frame["type"] == "control_request":
        op = frame["request"]["subtype"]
        reply = {}
        if op == "initialize":
            reply = {"commands": [], "agents": [], "models": [], "available_output_styles": [],
                     "output_style": "default", "account": {"apiProvider": "firstParty",
                     "tokenSource": "claude.ai", "subscriptionType": "max",
                     "apiKeySource": "apiKeyHelper" if mode == "key" else "none"}}
        if op == "mcp_status":
            reply = {"mcpServers": ["unexpected"] if mode == "tools" else []}
        if op == "get_settings":
            reply = {"effective": {"disableAllHooks": True, "env": {"ANTHROPIC_BASE_URL":
                     "https://gateway.invalid" if mode == "gateway" else "https://api.anthropic.com"}}, "sources": []}
        if op == "get_usage":
            reply = {"session": {}, "rate_limits_available": False}
        send({"type": "control_response", "response": {"subtype": "success",
              "request_id": frame["request_id"], "response": reply}})
    elif frame["type"] == "user":
        text = frame["message"]["content"]
        record(text)
        send({"type": "system", "subtype": "init", "tools": [], "mcp_servers": []})
        if text == "Edit the project.":
            pieces = ["W"]
        elif text == "project result":
            pieces = ["완료"]
        else:
            pieces = ["S", ":", "W" if text == "Repeat W." else "안녕", "!"]
        for piece in pieces:
            send({"type": "stream_event", "event": {"type": "content_block_delta",
                  "delta": {"type": "text_delta", "text": piece}}})
        send({"type": "result", "subtype": "success", "is_error": False, "result": "".join(pieces)})
