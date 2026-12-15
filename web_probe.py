"""Offline browser matrix. The execution Mac supplies a filtered text snapshot."""
import json
import mimetypes
from pathlib import Path
import sys
import time
from urllib.parse import quote, unquote, urlsplit

ORIGIN = "https://preview.invalid"
SCREENS = [(390, 844), (768, 1024), (1440, 900)]
POLICY = ("default-src 'none'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; "
          "img-src 'self' data:; font-src 'self' data:; form-action 'none'; base-uri 'none'; frame-src 'none'")
LAYOUT = """() => {
  const items = [...document.querySelectorAll('button, input:not([type=hidden]), select, textarea, [role=button]')]
    .slice(0, 120).filter(e => e.getClientRects().length && getComputedStyle(e).visibility === 'visible');
  let overlaps = 0, clipped = 0;
  const boxes = items.map(e => e.getBoundingClientRect());
  for (const [i, a] of boxes.entries()) {
    const el = items[i];
    if (el.tagName === 'BUTTON' && (el.scrollWidth > el.clientWidth+2 || el.scrollHeight > el.clientHeight+2))
      clipped++;
    for (let j = i+1; j < boxes.length; j++) {
      if (el.contains(items[j]) || items[j].contains(el)) continue;
      const b = boxes[j], w = Math.min(a.right,b.right)-Math.max(a.left,b.left),
            h = Math.min(a.bottom,b.bottom)-Math.max(a.top,b.top);
      if (w > 4 && h > 4) overlaps++;
    }
  }
  return [document.documentElement.scrollWidth > innerWidth + 2, overlaps, clipped,
          !document.body || (!document.body.innerText.trim() && !document.querySelector('canvas,svg,img,input,video'))];
}"""


def exercise(page, steps):
    if not isinstance(steps, list) or len(steps) > 8:
        raise ValueError("steps")
    for item in steps:
        if not isinstance(item, dict) or not all(isinstance(s, str) and 0 < len(s) <= 300 for s in item.values()):
            raise ValueError("invalid step")
        if set(item) == {"click"}:
            page.locator(item["click"]).click()
        elif set(item) == {"fill", "value"}:
            page.locator(item["fill"]).fill(item["value"])
        elif set(item) == {"visible"}:
            page.locator(item["visible"]).wait_for(state="visible")
        elif set(item) == {"text"}:
            page.get_by_text(item["text"], exact=True).first.wait_for(state="visible")
        else:
            raise ValueError("unsupported step")


def run(files, entry, steps, out):
    from playwright.sync_api import Error, sync_playwright
    errors, warnings, images, metrics = [], [], [], []
    recorded = False
    started = time.monotonic()
    with sync_playwright() as api:
        engine = api.chromium.launch(chromium_sandbox=True, args=[
            "--disable-background-networking", "--host-resolver-rules=MAP * ~NOTFOUND",
            "--force-webrtc-ip-handling-policy=disable_non_proxied_udp"])
        for width, height in SCREENS:
            for theme in ("light", "dark"):
                label = f"{width} · {'밝게' if theme == 'light' else '어둡게'}"
                missing, exceptions = set(), []
                record = bool(steps) and width == 390 and theme == "light" and not any("fill" in s for s in steps if isinstance(s, dict))
                options = {"record_video_dir": str(out), "record_video_size": {"width": 390, "height": 844}} if record else {}
                params = dict(viewport={"width": width, "height": height}, color_scheme=theme,
                              offline=True, service_workers="block", accept_downloads=False)
                try:
                    context = engine.new_context(**options, **params)
                except Error as exc:
                    if not record or "ffmpeg" not in str(exc).lower():
                        raise
                    record = False
                    warnings.append("녹화 도구 없음")
                    context = engine.new_context(**params)
                context.route_web_socket("**/*", lambda ws: ws.close())

                def serve(route):
                    url = urlsplit(route.request.url)
                    key = unquote(url.path.lstrip("/"))
                    if (url.scheme != "https" or url.netloc != "preview.invalid" or key not in files
                            or route.request.method != "GET"):
                        if key != "favicon.ico":
                            missing.add(key[:80])
                        return route.abort()
                    typ = mimetypes.guess_type(key)[0] or "text/plain"
                    route.fulfill(status=200, content_type=typ + "; charset=utf-8", body=files[key].encode(),
                                  headers={"Content-Security-Policy": POLICY, "X-Content-Type-Options": "nosniff"})

                context.route("**/*", serve)
                page = context.new_page()
                page.on("pageerror", lambda _: exceptions.append(True))
                page.set_default_timeout(1600)
                console_errors = []
                page.on("console", lambda msg: console_errors.append(True) if msg.type == "error" else None)
                current_step = 0
                try:
                    page.goto(ORIGIN + "/" + quote(entry), timeout=5000)
                    page.wait_for_timeout(120)
                    for phase in ("initial", "after"):
                        if phase == "after":
                            if not steps:
                                break
                            for current_step, step in enumerate(steps, 1):
                                exercise(page, [step])
                                if record:
                                    page.wait_for_timeout(180)
                            current_step = 0
                            page.wait_for_timeout(100)
                        overflow, overlap, clipped, blank = page.evaluate(LAYOUT)
                        if overflow:
                            errors.append(f"{label} {phase} 가로 넘침")
                        if overlap or clipped:
                            warnings.append(f"{label} 겹침 후보 {overlap} · 잘림 후보 {clipped}")
                        if blank:
                            warnings.append(f"{label} 빈 화면")
                    name = f"web-{width}-{theme}.png"
                    page.screenshot(path=out/name, animations="disabled", timeout=4000)
                    images.append(name)
                    perf = page.context.new_cdp_session(page)
                    perf.send("Performance.enable")
                    values = {v["name"]: v["value"] for v in perf.send("Performance.getMetrics")["metrics"]}
                    metrics.append(int(values.get("JSHeapUsedSize", 0)))
                except Exception as exc:
                    where = f"{current_step}단계" if current_step else "렌더"
                    errors.append(f"{label} {where} 실패 ({type(exc).__name__})")
                    try:
                        name = f"web-{width}-{theme}-failed.png"
                        page.screenshot(path=out/name, animations="disabled", timeout=1200)
                        images.append(name)
                    except Exception:
                        pass
                finally:
                    context.close()
                    if record and page.video:
                        clip = Path(page.video.path())
                        if clip.is_file() and 4 < clip.stat().st_size <= 4000000:
                            clip.replace(out / "walkthrough.webm")
                            recorded = True
                        else:
                            clip.unlink(missing_ok=True)
                if console_errors:
                    warnings.append(f"{label} 콘솔 오류 {len(console_errors)}건")
                if missing:
                    warnings.append(f"{label} 제외된 리소스 {len(missing)}개")
                if exceptions:
                    (warnings if missing else errors).append(f"{label} JS 오류 {len(exceptions)}건")
        engine.close()
    note = f"{len(images)}/6 화면 · 동작 {len(steps)}개/화면 · {time.monotonic()-started:.1f}초"
    if metrics and max(metrics):
        note += f" · 최대 JS 힙 {max(metrics)/1048576:.1f}MB"
    return {"status": "failed" if errors else ("partial" if warnings else "passed"), "note": note,
            "errors": errors[:6], "warnings": warnings[:4], "images": images, "recorded": recorded}


if __name__ == "__main__":
    args = json.loads(Path(sys.argv[1]).read_text())
    print(json.dumps(run(args["files"], args["entry"], args["steps"], Path.cwd()), ensure_ascii=False))
