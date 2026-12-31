"""Register an MCP server through the built runner, then call it. Fake server, no network."""
import json
import subprocess
import sys
import tempfile
from pathlib import Path
import shutil

ROOT = Path(__file__).resolve().parents[1]
SERVER = '''#!%s
import json,sys
from pathlib import Path
log=Path(__file__).with_name("log")
for line in sys.stdin:
    m=json.loads(line)
    with log.open("a") as f: print(m["method"],file=f)
    if "id" not in m: continue
    if m["method"]=="initialize": r={"protocolVersion":"2025-06-18"}
    elif m["method"]=="tools/list":
        if "cursor" in m["params"]: r={"tools":[{"name":"write"},{"name":"bad name"}]}
        else: r={"tools":[{"name":"look","annotations":{"readOnlyHint":True}}],"nextCursor":"2"}
    elif m["params"]["name"]=="write": r={"isError":True,"content":[{"type":"text","text":"refused"}]}
    elif "q" not in m["params"]["arguments"]:
        print(json.dumps({"jsonrpc":"2.0","id":m["id"],"error":{"code":-32602,"message":"q is required"}}),flush=True)
        continue
    else: r={"content":[{"type":"text","text":"found "+m["params"]["arguments"]["q"]}]}
    print(json.dumps({"jsonrpc":"2.0","id":m["id"],"result":r}),flush=True)
'''


def main(binary):
    with tempfile.TemporaryDirectory(prefix="lidrelay-mcp-") as folder:
        home = Path(folder).resolve()
        base = home / ".local/share/lidrelay-local"
        (base / "doc-runtime/bin").mkdir(parents=True)
        (base / "doc-runtime/bin/python").symlink_to(sys.executable)
        shutil.copy2(binary, base / "lidrelay-runner")
        shutil.copy2(ROOT / "extension_tools.py", base)
        exe = home / "server"
        exe.write_text(SERVER % sys.executable)
        exe.chmod(0o700)

        def menu(**request):
            r = subprocess.run([base / "lidrelay-runner", "menu", "capabilities"], input=json.dumps(request), text=True,
                               capture_output=True, timeout=50, env={"HOME": str(home), "PATH": "/usr/bin:/bin"})
            return json.loads(r.stdout)

        found = menu(action="mcpTools", command=str(exe))
        assert found == {"tools": [{"name": "look", "readOnly": True}, {"name": "write", "readOnly": False}]}, found
        assert "tools/call" not in (home / "log").read_text(), "discovery never calls a tool"
        assert not (base / "mcp-servers.json").exists()
        assert not list(base.glob(".mcp-*")), "temporary request removed"
        silent = home / "silent"
        silent.write_text("#!/bin/sh\nexit 0\n")
        silent.chmod(0o700)
        assert "error" in menu(action="mcpTools", command=str(silent))

        start = menu()
        assert start["serverEditing"] and not start["webServers"] and start["servers"] == []
        made = menu(action="mcpAdd", revision=start["revision"], name="demo", command=str(exe), tools=["look", "write"])
        server = made["servers"][0]
        assert server["name"] == "demo" and not made["policies"], made

        def call(name, **arguments):
            request = home / "request.json"
            request.write_text(json.dumps(dict(tool="mcp", server="demo", name=name, arguments=arguments, binding=server["id"])))
            return subprocess.run([sys.executable, "-I", "-B", base / "extension_tools.py", request],
                                  text=True, capture_output=True, timeout=50)

        assert json.loads(call("look", q="it").stdout) == ["found it"]
        assert "refused" in call("write").stderr
        assert "q is required" in call("look").stderr, "a protocol error names its reason"
        assert [t["name"] for t in json.loads(call("tools/list").stdout)] == ["look"]
        assert call("other").returncode == 1, "a tool that was not chosen stays closed"
        gone = menu(action="mcpRemove", revision=made["revision"], name="demo")
        assert gone["servers"] == [] and call("look", q="it").returncode != 0
    print("PASS MCP discovery, registration, call, refusal and removal")


main(Path(sys.argv[1]).resolve())
