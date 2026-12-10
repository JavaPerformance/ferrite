#!/usr/bin/env python3
"""A stand-in for `claude` and `codex` in tests (nothing leaves the machine).

Installed under the name `claude` or `codex` (the mode comes from the file
name). It records how it was started (arguments, working directory, a few
environment variables, its stdin, the MCP config file's mode) as JSON lines
in $MOCK_LOG (with the model, effort and resumed session it was given;
an effort Claude Code does not know fails like the real CLI), finds
Ferrite's MCP server the way the real CLI would (Claude
Code: the --mcp-config file's URL and Authorization header; Codex: the
`-c mcp_servers.ferrite.*` overrides and the token's environment variable),
then plays the script in $MOCK_SCRIPT: a JSON object with "fresh" and
"resume" step lists (picked by whether it was asked to resume). Steps:

  {"emit": {...}}            print one JSON line
  {"emit_split": {...}}      print it in two writes with a pause between
  {"call": TOOL, "args": {}} call a tool on the MCP server over HTTP
  {"stderr": "text"}         write to stderr
  {"sleep": SECONDS}
  {"sleeper": SECONDS}       start a grandchild `sleep` (records its pid)
  {"wait_stdin_eof": true}   read stdin until it is closed
  {"exit": CODE}
"""

import json
import os
import subprocess
import sys
import time
import urllib.request

MODE = "codex" if os.path.basename(sys.argv[0]).startswith("codex") else ("gemini" if os.path.basename(sys.argv[0]).startswith("gemini") else "claude")
ARGS = sys.argv[1:]
LOG = os.environ.get("MOCK_LOG", "")


def log(kind, **kw):
    if not LOG:
        return
    rec = {"inv": os.getpid(), "kind": kind}
    rec.update(kw)
    with open(LOG, "a") as f:
        f.write(json.dumps(rec) + "\n")


def out(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()


if MODE == "gemini" and ARGS == ["--help"]:
    print("--skip-trust --policy --allowed-mcp-server-names --output-format --extensions")
    sys.exit(0)
if ARGS[:1] == ["--version"]:
    print("9.9.9 (mock %s)" % MODE)
    sys.exit(0)
if MODE == "codex" and ARGS[:2] == ["features", "list"]:
    for name, stage, on in [("shell_tool", "stable", "true"), ("unified_exec", "stable", "true"),
                            ("apps", "stable", "true"), ("memories", "stable", "true"),
                            ("view_image", "stable", "true"), ("old_thing", "removed", "false")]:
        print("%-40s %-18s %s" % (name, stage, on))
    sys.exit(0)


class Mcp:
    """A minimal MCP streamable HTTP client."""

    def __init__(self, url, auth):
        self.url, self.auth, self.sid, self.n = url, auth, None, 0

    def post(self, body, want=None):
        h = {"Content-Type": "application/json", "Accept": "application/json, text/event-stream",
             "Authorization": self.auth}
        if self.sid:
            h["Mcp-Session-Id"] = self.sid
            h["MCP-Protocol-Version"] = "2025-06-18"
        req = urllib.request.Request(self.url, data=json.dumps(body).encode(), headers=h, method="POST")
        r = urllib.request.urlopen(req, timeout=300)
        sid = r.headers.get("Mcp-Session-Id")
        if sid:
            self.sid = sid
        if want is None:
            r.read()
            r.close()
            return None
        if "text/event-stream" in r.headers.get("Content-Type", ""):
            data = []
            while True:
                line = r.readline()
                if not line:
                    break
                line = line.decode().rstrip("\r\n")
                if line.startswith("data:"):
                    data.append(line[5:].lstrip())
                elif line == "" and data:
                    text = "\n".join(data)
                    data = []
                    if text.strip():
                        msg = json.loads(text)
                        if msg.get("id") == want:
                            r.close()
                            return msg
            raise RuntimeError("no response")
        return json.loads(r.read())

    def start(self):
        self.n += 1
        self.post({"jsonrpc": "2.0", "id": self.n, "method": "initialize",
                   "params": {"protocolVersion": "2025-06-18", "capabilities": {},
                              "clientInfo": {"name": "mock-cli", "version": "1"}}}, self.n)
        self.post({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def call(self, name, args):
        self.n += 1
        m = self.post({"jsonrpc": "2.0", "id": self.n, "method": "tools/call",
                       "params": {"name": name, "arguments": args}}, self.n)
        return m["result"]


def arg_after(flag):
    for i, a in enumerate(ARGS[:-1]):
        if a == flag:
            return ARGS[i + 1]
    return None


def overrides():
    o = {}
    for i, a in enumerate(ARGS[:-1]):
        if a == "-c" and "=" in ARGS[i + 1]:
            k, v = ARGS[i + 1].split("=", 1)
            o[k] = v
    return o


start = {"argv": ARGS, "cwd": os.getcwd(), "pgid": os.getpgid(0),
         "env": {k: os.environ.get(k) for k in ["FERRITE_MCP_TOKEN", "ANTHROPIC_API_KEY", "OPENAI_API_KEY",
                                                 "CLAUDE_CODE_MCP_AUTO_BACKGROUND_MS",
                                                 "CLAUDE_CODE_AUTO_COMPACT_WINDOW"]}}
EFFORTS = ["low", "medium", "high", "xhigh", "max"]
if MODE == "claude":
    resume = "--resume" in ARGS
    # The model and effort of this run (a speed mode), on a resume too.
    start["model"], start["effort"] = arg_after("--model"), arg_after("--effort")
    start["resume_id"] = arg_after("--resume")
    if start["effort"] is not None and start["effort"] not in EFFORTS:
        sys.stderr.write("error: option '--effort <level>' argument '%s' is invalid\n" % start["effort"])
        log("start", **start)
        sys.exit(1)
    path = arg_after("--mcp-config")
    cfg = json.load(open(path))
    start["mcp_config_mode"] = oct(os.stat(path).st_mode & 0o777)
    start["mcp_config_path"] = path
    srv = cfg["mcpServers"]["ferrite"]
    start["mcp_type"] = srv.get("type")
    url, auth = srv["url"], srv["headers"]["Authorization"]
    first = sys.stdin.readline()
    start["stdin"] = first
elif MODE == "gemini":
    resume = "--resume" in ARGS
    start["model"] = arg_after("--model")
    start["resume_id"] = arg_after("--resume")
    with open(".gemini/settings.json") as handle:
        cfg = json.load(handle)
    srv = cfg["mcpServers"]["ferrite"]
    url = os.path.expandvars(srv["httpUrl"])
    auth = os.path.expandvars(srv["headers"]["Authorization"])
    start["stdin"] = sys.stdin.read()
else:
    resume = ARGS[1:2] == ["resume"]
    o = overrides()
    start["model"] = arg_after("-m")
    start["effort"] = json.loads(o["model_reasoning_effort"]) if "model_reasoning_effort" in o else None
    start["resume_id"] = ARGS[-2] if resume else None
    url = json.loads(o["mcp_servers.ferrite.url"])
    var = json.loads(o["mcp_servers.ferrite.bearer_token_env_var"])
    auth = "Bearer " + os.environ.get(var, "")
    start["stdin"] = sys.stdin.read()
log("start", **start)

script = json.load(open(os.environ["MOCK_SCRIPT"]))
mcp = None
for step in script["resume" if resume else "fresh"]:
    if "emit" in step:
        out(step["emit"])
    elif "emit_split" in step:
        line = json.dumps(step["emit_split"]) + "\n"
        half = len(line) // 2
        sys.stdout.write(line[:half])
        sys.stdout.flush()
        time.sleep(0.2)
        sys.stdout.write(line[half:])
        sys.stdout.flush()
    elif "call" in step:
        if mcp is None:
            mcp = Mcp(url, auth)
            mcp.start()
        r = mcp.call(step["call"], step.get("args", {}))
        texts = [c.get("text", "") for c in r.get("content", []) if c.get("type") == "text"]
        images = [c for c in r.get("content", []) if c.get("type") == "image"]
        log("call", tool=step["call"], is_error=bool(r.get("isError")), text="\n".join(texts), images=len(images))
    elif "stderr" in step:
        sys.stderr.write(step["stderr"] + "\n")
        sys.stderr.flush()
    elif "sleep" in step:
        time.sleep(step["sleep"])
    elif "sleeper" in step:
        p = subprocess.Popen(["sleep", str(step["sleeper"])])
        log("sleeper", pid=p.pid)
    elif "wait_stdin_eof" in step:
        rest = sys.stdin.read()
        log("stdin_eof", rest=rest)
    elif "exit" in step:
        log("end", code=step["exit"])
        sys.exit(step["exit"])
log("end", code=0)
