"""One approved tool invocation. The request file and this module are outside work/."""
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

BASE = Path(__file__).resolve().parent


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
    env = {"HOME": str(Path.home()), "PATH": f"{Path.home()}/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin"}
    with tempfile.TemporaryDirectory() as folder:
        proc = subprocess.Popen([config["command"], *config.get("args", [])], cwd=folder, env=env,
                                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)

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
                    return reply["result"]
            raise ValueError("no result")

        try:
            init = send("initialize", {"protocolVersion": "2025-03-26", "capabilities": {},
                        "clientInfo": {"name": "LidRelay", "version": "0.3.0"}}, 1)
            if init["protocolVersion"] not in ("2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"):
                raise ValueError("unsupported protocol")
            send("notifications/initialized", {})
            if name == "tools/list":
                tools = send(name, {}, 2)["tools"]
                return json.dumps([v for v in tools if v["name"] in config["tools"]], ensure_ascii=False)[:5400]
            result = send("tools/call", {"name": name, "arguments": request["arguments"]}, 2)
            if result.get("isError"):
                raise ValueError("tool failed")
            text = [x["text"] for x in result.get("content", []) if x.get("type") == "text"]
            return json.dumps(result.get("structuredContent", text), ensure_ascii=False)[:5400]
        finally:
            proc.stdin.close()
            try:
                proc.wait(timeout=1)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()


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
        page.set_content(f'<meta http-equiv="Content-Security-Policy" content="{policy}">' + html)
        for step in request["steps"]:
            if "fill" in step:
                page.locator(step["fill"]).fill(step["value"])
            elif "click" in step:
                page.locator(step["click"]).click()
            else:
                page.locator(step["wait"]).wait_for()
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
        print(browser(action, file) if action["tool"] == "browser" else mcp(action))
    except Exception as exc:
        sys.exit("Tool request failed: " + type(exc).__name__)
