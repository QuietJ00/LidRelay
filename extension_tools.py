"""One approved tool invocation. The request file and this module are outside work/."""
import contextlib
import hashlib
import importlib.util
import json
import re
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile

BASE = Path(__file__).resolve().parent


class ToolError(Exception):
    """The tool ran and refused. Its own words are safe to show after redaction."""


def refusal(result):
    """The reason a tool gave, on one line, without anything that looks like a credential."""
    text = " ".join(str(x.get("text", "")) for x in result.get("content") or [] if isinstance(x, dict))
    text = re.sub(r"[\x00-\x1f\x7f]+", " ", text)
    text = re.sub(r"(?i)\b(authorization|bearer|token|password|secret|api[_-]?key)\b\W{0,4}(?:bearer\s+)?[^\s,;]+", r"\1 [hidden]", text)
    text = re.sub(r"[A-Za-z0-9_\-+/=.]{32,}", "[hidden]", text)
    return " ".join(text.split())[:400] or "no reason given"


class NotStarted(Exception):
    """No tools/call message has been sent."""


def deadline(*_):
    raise TimeoutError("MCP deadline exceeded")


def mcp(request):
    settings = BASE / "mcp-servers.json"
    if settings.is_symlink() or settings.stat().st_mode & 0o077 or settings.stat().st_uid != os.getuid():
        raise ValueError("invalid configuration")
    server = request["server"]
    config = json.loads(settings.read_text())["mcpServers"][server]
    binding = json.dumps([server, config], ensure_ascii=False, separators=(",", ":")).encode()
    name = request["name"]
    if hashlib.sha256(binding).hexdigest() != request["binding"] or (
            name != "tools/list" and name not in config["tools"]):
        raise ValueError("changed configuration")
    dispatched = False
    try:
        with connection(config) as send:
            signal.alarm(35)
            if name == "tools/list":
                tools = send(name, {}, 2)["tools"]
                return json.dumps([v for v in tools if v["name"] in config["tools"]], ensure_ascii=False)[:5400]
            dispatched = True
            result = send("tools/call", {"name": name, "arguments": request["arguments"]}, 2)
            if result.get("isError"):
                raise ToolError(refusal(result))
            text = [x["text"] for x in result.get("content", []) if x.get("type") == "text"]
            return json.dumps(result.get("structuredContent", text), ensure_ascii=False)[:5400]
    except Exception as exc:
        if not dispatched:
            raise NotStarted() from exc
        raise


def mcp_tools(request):
    """The names a server offers, before it is registered. Calls no tool."""
    found, cursor = {}, None
    with connection(request) as send:
        signal.alarm(10)
        for page in range(4):
            reply = send("tools/list", {"cursor": cursor} if cursor else {}, page + 2)
            for tool in reply["tools"]:
                name = tool["name"]
                if re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._-]{0,79}", name) and len(found) < 64:
                    found[name] = (tool.get("annotations") or {}).get("readOnlyHint") is True
            cursor = reply.get("nextCursor")
            if not cursor:
                break
    return json.dumps([{"name": name, "readOnly": flag} for name, flag in found.items()])


@contextlib.contextmanager
def connection(config):
    """An initialized server process. It never outlives the block."""
    env = {"HOME": str(Path.home()), "PATH": f"{Path.home()}/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin"}
    with tempfile.TemporaryDirectory() as folder:
        proc = subprocess.Popen([config["command"], *config.get("args", [])], cwd=folder, env=env,
                                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                                start_new_session=True)

        def send(method, params, number=None):
            payload = {"jsonrpc": "2.0", "method": method, "params": params}
            if number is not None:
                payload["id"] = number
            proc.stdin.write(json.dumps(payload).encode() + b"\n")
            proc.stdin.flush()
            if number is None:
                return
            for _ in range(64):
                line = proc.stdout.readline(1024 * 1024)
                if not line.endswith(b"\n"):
                    raise ValueError("invalid message")
                reply = json.loads(line)
                if reply.get("id") == number and "method" not in reply:
                    if "error" in reply:
                        # The server names a wrong argument here. Without it the caller cannot correct the call.
                        error = reply["error"]
                        text = error.get("message", "") if isinstance(error, dict) else error
                        raise ToolError(refusal({"content": [{"text": text}]}))
                    return reply["result"]
            raise ValueError("no result")

        try:
            signal.signal(signal.SIGALRM, deadline)
            signal.signal(signal.SIGTERM, deadline)
            signal.alarm(18)
            init = send("initialize", {"protocolVersion": "2025-03-26", "capabilities": {},
                        "clientInfo": {"name": "LidRelay", "version": "0.3.0"}}, 1)
            if init["protocolVersion"] not in ("2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"):
                raise ValueError("unsupported protocol")
            send("notifications/initialized", {})
            yield send
        finally:
            signal.alarm(0)
            try:
                os.killpg(proc.pid, signal.SIGKILL)
            except (ProcessLookupError, PermissionError):
                if proc.poll() is None:
                    proc.kill()
            proc.wait()
            proc.stdin.close()


def browser(request, path):
    from playwright.sync_api import sync_playwright
    if "file" in request:
        source = path.parent / "work" / request["file"]
        if source.resolve() != source or not source.is_relative_to(path.parent / "work"):
            raise ValueError("unsafe path")
        raw = source.read_bytes()
        if hashlib.sha256(raw).hexdigest() != request["sha256"]:
            raise ValueError("source changed")
        html = raw.decode("utf-8")
    else:
        spec = importlib.util.spec_from_file_location("agent_http", BASE / "agent_http.py")
        http = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(http)
        html = http.public_page(request["url"], 2_000_000)
    with sync_playwright() as api:
        engine = api.chromium.launch(chromium_sandbox=True, args=[
            "--disable-background-networking", "--host-resolver-rules=MAP * ~NOTFOUND",
            "--force-webrtc-ip-handling-policy=disable_non_proxied_udp"])
        context = engine.new_context(service_workers="block", accept_downloads=False, offline=True)
        context.route("**/*", lambda route: route.abort())
        context.route_web_socket("**/*", lambda ws: ws.close())
        page = context.new_page()
        page.set_default_timeout(4000)
        policy = "default-src 'none';script-src 'unsafe-inline';style-src 'unsafe-inline';img-src data:;form-action 'none';base-uri 'none';frame-src 'none'"
        page.set_content(f'<!doctype html><meta http-equiv="Content-Security-Policy" content="{policy}">' + html)
        spec = importlib.util.spec_from_file_location("browser_live", BASE / "browser_live.py")
        live = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(live)
        live.execute(page, request["steps"], path.parent)
        page.screenshot(path=str(path) + ".png", animations="disabled", timeout=5000)
        result = {"title": page.title()[:180], "overflow": page.evaluate(
            "document.documentElement.scrollWidth > innerWidth"),
            "text": page.locator("body").inner_text()[:4500]}
        engine.close()
        return json.dumps(result, ensure_ascii=False)


if __name__ == "__main__":
    try:
        file = Path(sys.argv[1]).resolve()
        action = json.loads(file.read_text())
        kinds = {"browser": lambda: browser(action, file), "mcp": lambda: mcp(action),
                 "mcp-tools": lambda: mcp_tools(action)}
        print(kinds[action["tool"]]())
    except NotStarted:
        print("MCP connection failed before dispatch. Check server login and settings.", file=sys.stderr)
        sys.exit(78)
    except ToolError as exc:
        sys.exit("Tool request failed: " + str(exc))
    except Exception as exc:
        sys.exit("Tool request failed: " + type(exc).__name__)
