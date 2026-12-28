"""Offline browser matrix. The execution Mac supplies a filtered text snapshot."""
import hashlib
import re
import json
import mimetypes
import os
import signal
from pathlib import Path
import sys
import time
import unicodedata
from urllib.parse import quote, unquote, urlsplit

ORIGIN = "https://preview.invalid"
SCREENS = [(390, 844), (768, 1024), (1440, 900)]
POLICY = ("default-src 'none'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; "
          "img-src 'self' data: blob:; font-src 'self' data:; media-src 'self' data: blob:; connect-src 'self'; "
          "worker-src 'self'; form-action 'self'; base-uri 'none'; frame-src 'none'")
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


# Milliseconds a requested step may take. A step that never works still fails.
STEP_TIMEOUT = 5000
# Watches for any observable reaction. Copying, printing, dialogs, storage,
# scrolling and downloads count, so quiet but working controls are not flagged.
WATCH = """() => {
  if (window.__probe) return;
  const p = window.__probe = {seen: new WeakSet(), effects: 0};
  const hit = () => { p.effects++; };
  new MutationObserver(hit).observe(document, {subtree:true, childList:true, attributes:true, characterData:true});
  for (const name of ['scroll','invalid','submit','change','play','pause','toggle','close','fullscreenchange'])
    document.addEventListener(name, hit, true);
  addEventListener('hashchange', hit);
  const wrap = (o, k) => { try { const f = o && o[k]; if (typeof f === 'function')
    o[k] = function (...a) { hit(); return f.apply(this, a); }; } catch {} };
  wrap(window, 'print'); wrap(window, 'open'); wrap(window, 'fetch'); wrap(window, 'requestAnimationFrame');
  wrap(navigator, 'share'); wrap(history, 'pushState'); wrap(history, 'replaceState');
  wrap(Storage.prototype, 'setItem'); wrap(Storage.prototype, 'removeItem'); wrap(Storage.prototype, 'clear');
  wrap(URL, 'createObjectURL'); if (navigator.clipboard) wrap(navigator.clipboard, 'writeText');
  wrap(document, 'execCommand'); wrap(window, 'getSelection');
}"""
NEXT = """(quiet) => {
  const shown = e => { const s = getComputedStyle(e), r = e.getBoundingClientRect();
    return e.getClientRects().length && s.visibility === 'visible' && r.width > 1 && r.height > 1; };
  for (const e of document.querySelectorAll('button, summary, [role=button], [role=tab], [role=menuitem], [role=switch], input[type=button], input[type=submit], input[type=checkbox], input[type=radio]')) {
    if (window.__probe.seen.has(e) || e.disabled || e.getAttribute('aria-disabled') === 'true' || !shown(e)) continue;
    window.__probe.seen.add(e);
    return e;
  }
  return null;
}"""
LABEL = """e => (e.getAttribute('aria-label') || e.innerText || e.value || e.title || e.id || e.tagName)
  .trim().replace(/\\s+/g, ' ').slice(0, 40)"""
FILL = """() => {
  let count = 0;
  const samples = {email:'test@localhost', url:'https://example.com', tel:'202-555-0117', date:'2026-01-15',
                   time:'09:30', month:'2026-01', week:'2026-W03', 'datetime-local':'2026-01-15T09:30', color:'#336699'};
  for (const e of [...document.querySelectorAll('input, textarea, select')].slice(0, 40)) {
    if (e.disabled || e.readOnly || !e.getClientRects().length) continue;
    if (e.tagName === 'SELECT') { if (e.options.length > 1) e.selectedIndex = 1; else continue; }
    else if (['checkbox','radio','button','submit','reset','file','image','hidden','range','password'].includes(e.type)) continue;
    else if (e.value) continue;
    else {
      const value = e.type === 'number' ? (e.min || '1') : samples[e.type] || '테스트';
      const proto = e.tagName === 'TEXTAREA' ? HTMLTextAreaElement : HTMLInputElement;
      Object.getOwnPropertyDescriptor(proto.prototype, 'value').set.call(e, value);
    }
    e.dispatchEvent(new Event('input', {bubbles:true}));
    e.dispatchEvent(new Event('change', {bubbles:true}));
    count++;
  }
  return count;
}"""
LINKS = """() => [...document.querySelectorAll('a[href]')].slice(0, 200).map(a => {
  try {
  const u = new URL(a.href, location.href), raw = a.getAttribute('href').trim();
  const text = (a.getAttribute('aria-label') || a.innerText || raw).trim().replace(/\\s+/g, ' ').slice(0, 40);
  let kind = 'page';
  if (!/^https?:$/.test(u.protocol)) kind = 'other';
  else if (u.origin !== location.origin) kind = 'external';
  else if (u.pathname === location.pathname && raw.includes('#')) kind = 'anchor';
  const id = decodeURIComponent(u.hash.slice(1));
  const found = !id || /^[/!]/.test(id) || id === 'top' || !!document.getElementById(id) || document.getElementsByName(id).length > 0;
  return {kind, path: u.pathname, text, found};
  } catch { return {kind:'anchor', path:'', text:'잘못된 링크', found:false}; }
})"""
OFFENDER = """() => {
  let worst = null, right = innerWidth + 2;
  for (const e of [...document.body.querySelectorAll('*')].slice(0, 4000)) {
    const r = e.getBoundingClientRect();
    if (r.width && r.right > right) { right = r.right; worst = e; }
  }
  if (!worst) return '';
  const name = worst.tagName.toLowerCase() + (worst.id ? '#' + worst.id : '')
    + (typeof worst.className === 'string' && worst.className.trim() ? '.' + worst.className.trim().split(/\\s+/)[0] : '');
  return `${name.slice(0, 60)} (${Math.round(right)}px)`;
}"""


def brief(value, limit=160):
    text = re.sub(r"\s+", " ", str(value).replace(ORIGIN, "")).strip()
    return text[:limit]


def resolve(files, root, raw):
    """Match how a static host serves the folder that contains the entry page."""
    key = unquote(raw.lstrip("/"))
    if key.endswith("/") or not key:
        key += "index.html"
    for name in (key, root + key):
        for form in (name, unicodedata.normalize("NFC", name), unicodedata.normalize("NFD", name)):
            if form in files:
                return form
            if form + "/index.html" in files:
                return form + "/index.html"
    return None


COVERED = """e => {
  const r = e.getBoundingClientRect(), x = r.x + r.width / 2, y = r.y + r.height / 2;
  for (let n = document.elementFromPoint(x, y); n && n !== document.body && !n.contains(e); n = n.parentElement) {
    const b = n.getBoundingClientRect(), s = getComputedStyle(n);
    if (n.matches('dialog,[role=dialog],[role=alertdialog],[aria-modal=true]')
        || (['fixed', 'absolute'].includes(s.position) && b.width * b.height > innerWidth * innerHeight * .5
            && n.innerText.trim())) return true;
  }
  return false;
}"""


class Watchdog:
    """A page stuck in a loop blocks every call to it. Report that instead of vanishing."""

    def __init__(self, limit, stall=20):
        self.end, self.stall, self.at, self.label = time.monotonic() + limit, stall, None, ""

    def progress(self, label):
        self.at, self.label = time.monotonic(), label

    def check(self, *_):
        now = time.monotonic()
        stuck = self.at is not None and now - self.at > self.stall
        if not stuck and now < self.end:
            return
        text = f"{self.label} · 페이지 응답 없음 (무한 반복 또는 과도한 계산)" if stuck else "검사 시간 초과"
        print(json.dumps({"status": "failed" if stuck else "partial", "note": text, "errors": [text] if stuck else [],
                          "warnings": [] if stuck else [text], "images": [], "recorded": False, "details": [text]},
                         ensure_ascii=False), flush=True)
        os._exit(0)  # The browser exits with its closed pipe.


WATCHDOG = Watchdog(3600)


class Smoke:
    """Operate the page like a visitor. Only confirmed failures become errors."""

    def __init__(self, page, address, signals, budget):
        self.page, self.address, self.signals = page, address, signals
        self.deadline = time.monotonic() + budget
        self.errors, self.quiet, self.unsure, self.layered = [], [], [], []
        self.target = None
        self.controls = self.links = self.inputs = self.pages = 0
        self.complete = True

    def left(self):
        return self.deadline - time.monotonic()

    def open(self, address=None):
        WATCHDOG.progress("자동 조작")
        self.page.goto(address or self.address, timeout=5000)
        self.page.wait_for_timeout(80)
        self.page.evaluate(WATCH)
        self.signals["exceptions"].clear()
        self.signals["missing_pages"].clear()

    def fail(self, text):
        if text not in self.errors:
            self.errors.append(text)

    def effects(self):
        """None after a navigation, because the new document has no watcher yet."""
        count = self.page.evaluate("window.__probe ? window.__probe.effects : null")
        return None if count is None else count + self.signals["dialogs"] + len(self.signals["served"])

    def fresh_click(self, index):
        """Reload before blaming a control that an earlier click may have covered."""
        self.open()
        self.page.evaluate(FILL)
        target = None
        for _ in range(index + 1):
            target = self.page.evaluate_handle(NEXT).as_element()
            if target is None:
                return None
        self.target = target
        before = self.effects()
        target.click(timeout=900)
        self.page.wait_for_timeout(60)
        return self.effects() != before

    def run(self):
        self.open()
        rows = self.page.evaluate(LINKS)
        self.inputs = self.page.evaluate(FILL)
        self.page.wait_for_timeout(40)
        for text in self.signals["exceptions"][:1]:
            self.fail(f"입력 시 JS 오류 · {text}")
        self.signals["exceptions"].clear()
        doubtful, index = [], 0
        while index < 40:
            if self.left() < 1:
                self.complete = False
                break
            handle = self.page.evaluate_handle(NEXT).as_element()
            if handle is None:
                break
            label = self.page.evaluate(LABEL, handle) or "이름 없는 버튼"
            WATCHDOG.progress(f"‘{label}’ 클릭")
            before = self.effects()
            moved = False
            try:
                handle.click(timeout=700)
                self.page.wait_for_timeout(40)
                after = self.effects()
                moved = after is None
                if after == before:
                    doubtful.append((index, label))
            except Exception as problem:
                # The click landed, but the content policy stopped a form for another site.
                if "click action done" in str(problem):
                    moved = True
                else:
                    doubtful.append((index, label))
            if self.signals["exceptions"]:
                self.fail(f"‘{label}’ 클릭 시 JS 오류 · {self.signals['exceptions'][0]}")
            if self.signals["missing_pages"]:
                self.fail(f"‘{label}’ 이동 대상 없음 · {self.signals['missing_pages'][0]}")
                moved = True
            self.controls += 1
            index += 1
            if moved:
                # Return to the entry and skip the controls that were already used.
                self.open()
                for _ in range(index):
                    self.page.evaluate_handle(NEXT)
            self.signals["exceptions"].clear()
            self.signals["missing_pages"].clear()
        canvas = self.page.evaluate("!!document.querySelector('canvas,video,audio')")
        for index, label in doubtful[:6]:
            if self.left() < 2:
                self.complete = False
                break
            WATCHDOG.progress(f"‘{label}’ 다시 클릭")
            self.target = None
            try:
                reacted = self.fresh_click(index)
            except Exception:
                try:
                    layered = self.target is not None and self.page.evaluate(COVERED, self.target)
                except Exception:
                    layered = False
                if layered:
                    # A dialog that opens with the page is meant to cover the rest.
                    self.layered.append(label)
                    continue
                self.fail(f"‘{label}’ 누를 수 없음 · 다른 요소에 가려졌거나 움직임")
                continue
            if reacted is False and not canvas and label not in self.quiet:
                self.quiet.append(label)
        self.visit(rows)
        if self.left() > 0.5:
            self.open()
            self.page.evaluate("scrollTo(0, document.documentElement.scrollHeight)")
            self.page.wait_for_timeout(120)
            for text in self.signals["exceptions"][:1]:
                self.fail(f"스크롤 시 JS 오류 · {text}")
            broken = self.page.evaluate("[...document.images].filter(i => i.complete && !i.naturalWidth && i.getAttribute('src')).slice(0,3).map(i => i.getAttribute('src').slice(0,80))")
            for source in broken:
                # A file outside the snapshot is reported as missing, not as broken.
                path = self.page.evaluate("s => { const u = new URL(s, location.href); return u.origin === location.origin ? u.pathname : '' }", source)
                if path and resolve(*self.signals["site"], path):
                    self.fail(f"깨진 이미지 · {source}")
        return self

    def visit(self, rows):
        seen = set()
        for row in rows:
            if row["kind"] == "anchor":
                self.links += 1
                if not row["found"]:
                    self.fail(f"‘{row['text']}’ 연결 위치 없음")
            elif row["kind"] == "page" and row["path"] not in seen:
                seen.add(row["path"])
                if self.left() < 1 or len(seen) > 12:
                    self.complete = False
                    break
                self.follow(row)

    def follow(self, row):
        """A router may handle an address without a file, so click before judging."""
        self.links += 1
        if resolve(*self.signals["site"], row["path"]) is None:
            if not re.search(r"(?i)(?:/[^./]*|\.html?)$", row["path"]):
                self.unsure.append(brief(unquote(row["path"]), 60))
                return
            self.open()
            link = self.page.get_by_role("link", name=row["text"], exact=True).first
            try:
                link.click(timeout=700)
                self.page.wait_for_timeout(80)
            except Exception:
                self.signals["missing_pages"].append(row["path"])
            if self.signals["missing_pages"]:
                self.fail(f"‘{row['text']}’ 깨진 링크 · {brief(unquote(row['path']), 80)}")
            return
        self.open(ORIGIN + row["path"])
        self.pages += 1
        blank = self.page.evaluate(LAYOUT)[3]
        if blank:
            self.fail(f"‘{row['text']}’ 이동 후 빈 화면")

    def report(self):
        text = f"조작 확인 버튼 {self.controls}개 · 입력 {self.inputs}개 · 링크 {self.links}개"
        if not self.complete:
            text += " (시간 제한으로 일부)"
        if self.quiet:
            text += " · 반응 없는 버튼 후보 " + ", ".join(f"‘{x}’" for x in self.quiet[:3])
        if self.layered:
            text += f" · 대화상자에 가려 누르지 않은 버튼 {len(self.layered)}개"
        if self.unsure:
            text += f" · 스냅샷에 없는 링크 대상 {len(self.unsure)}개"
        return text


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
        elif set(item) == {"select", "value"}:
            page.locator(item["select"]).select_option(item["value"])
        elif set(item) == {"press"}:
            page.keyboard.press(item["press"])
        elif set(item) == {"scroll"}:
            page.locator(item["scroll"]).scroll_into_view_if_needed()
        elif set(item) == {"hidden"}:
            page.locator(item["hidden"]).first.wait_for(state="hidden")
        elif set(item) == {"visible"}:
            page.locator(item["visible"]).wait_for(state="visible")
        elif set(item) == {"text"}:
            page.get_by_text(item["text"], exact=True).first.wait_for(state="visible")
        else:
            raise ValueError("unsupported step")


def advance(context, page, step):
    """Run one step. A new tab can open late, so look there before calling it a failure."""
    from playwright.sync_api import TimeoutError
    if isinstance(step, dict) and isinstance(step.get("hidden"), str):
        # A page that never had the element says nothing about it. Ask the tab that has it.
        page.wait_for_load_state("domcontentloaded")
        for tab in [page, *reversed(context.pages)]:
            if tab.locator(step["hidden"]).count():
                exercise(tab, [step])
                return page
    try:
        exercise(page, [step])
    except TimeoutError:
        latest = context.pages[-1] if context.pages else page
        if latest == page:
            raise
        # The step changed nothing on the old page, so it is safe to run it here.
        page = latest
        exercise(page, [step])
    return page


def load_assets(directory, assets):
    result = {}
    for key, row in (assets or {}).items():
        if not re.search(r"(?i)\.(?:wasm|tflite|onnx|mp4|webm|wav|mp3|m4a|ogg|png|jpe?g|webp|gif|avif|ico|woff2?|ttf|otf)$", key):
            continue
        if type(row["id"]) is not int or row["id"] < 0:
            raise ValueError("Invalid asset ID")
        path = directory / str(row["id"])
        if path.is_symlink() or directory.is_symlink() or path.stat().st_size != row["size"]:
            raise ValueError("Invalid asset")
        data = path.read_bytes()
        if hashlib.sha256(data).hexdigest() != row["sha"]:
            raise ValueError("Asset changed")
        result[key] = data
    return result


def run(files, entry, steps, out, assets=None):
    policy = POLICY
    if assets:
        files = {**files, **assets}
        policy = policy.replace("script-src 'self'", "script-src 'self' 'wasm-unsafe-eval'")

    from playwright.sync_api import Error, sync_playwright
    errors, warnings, images, metrics, details = [], [], [], [], []
    absent, blocked = [], []
    crippled = False
    root = entry.rpartition("/")[0]
    root += "/" if root else ""

    def detail(text):
        if text not in details:
            details.append(text)

    recorded = False
    served = []
    started = time.monotonic()
    with sync_playwright() as api:
        engine = api.chromium.launch(chromium_sandbox=True, args=[
            "--disable-background-networking", "--host-resolver-rules=MAP * ~NOTFOUND",
            "--force-webrtc-ip-handling-policy=disable_non_proxied_udp"])
        def connect(context, missing, console, exceptions, pages=None):
            def log(msg):
                nonlocal crippled
                if msg.type != "error" or msg.text.strip() == "INFO: Created TensorFlow Lite XNNPACK delegate for CPU.":
                    return
                console.append(brief(msg.text))
                # The content policy stops external files before the router sees them.
                match = re.search(r"'https?://([^/']+)[^']*' violates", msg.text)
                if match:
                    if match[1][:80] not in blocked:
                        blocked.append(match[1][:80])
                    crippled = crippled or "script" in msg.text.partition("'http")[0] or "connect" in msg.text.lower()

            context.route_web_socket("**/*", lambda ws: ws.close())

            def serve(route):
                nonlocal crippled
                url = urlsplit(route.request.url)
                local = url.scheme == "https" and url.netloc == "preview.invalid"
                key = resolve(files, root, url.path) if local else None
                if key is None or route.request.method != "GET":
                    name = unquote(url.path.lstrip("/"))
                    # A form or button that leaves for a server or another site cannot be followed
                    # here. That is no fault of the page, but it is not confirmed either.
                    if (pages is not None and route.request.is_navigation_request()
                            and route.request.frame.parent_frame is None
                            and (not local or route.request.method == "GET" and re.fullmatch(r"(?:[^/]*/)*[^/.]*", name))):
                        label = f"서버 경로 /{name[:60]}" if local else url.netloc[:80]
                        if label not in blocked:
                            blocked.append(label)
                        served.append(label)
                        return route.fulfill(status=204)
                    if local and route.request.method == "POST" and route.request.is_navigation_request():
                        served.append(name)
                        # Needs a server. Keep the page as it is.
                        if "폼 전송(POST)" not in blocked:
                            blocked.append("폼 전송(POST)")
                        return route.fulfill(status=204)
                    if local and pages is not None and route.request.is_navigation_request():
                        pages.append(brief(name, 80))
                    elif local and route.request.method != "GET":
                        served.append(name)
                        crippled = crippled or route.request.resource_type in ("script", "fetch", "xhr")
                        label = f"서버 요청 {route.request.method} /{name[:60]}"
                        if label not in blocked:
                            blocked.append(label)
                    elif name != "favicon.ico":
                        missing.add(name[:80])
                        crippled = crippled or route.request.resource_type in ("script", "fetch", "xhr")
                        known, label = (absent, name[:80]) if local else (blocked, url.netloc[:80])
                        if label not in known:
                            known.append(label)
                    return route.abort()
                typ = mimetypes.guess_type(key)[0] or "text/plain"
                data = files[key]
                headers = {"Content-Security-Policy": policy, "X-Content-Type-Options": "nosniff",
                           "Permissions-Policy": "camera=(), microphone=(), geolocation=()"}
                status = 200
                if isinstance(data, str):
                    data = data.encode()
                    typ += "; charset=utf-8"
                else:
                    headers["Accept-Ranges"] = "bytes"
                    match = re.fullmatch(r"bytes=(\d+)-(\d*)", route.request.headers.get("range", ""))
                    if match:
                        start = int(match[1])
                        end = min(int(match[2] or len(data)-1), len(data)-1)
                        if start > end:
                            return route.fulfill(status=416, headers={"Content-Range": f"bytes */{len(data)}"})
                        headers["Content-Range"] = f"bytes {start}-{end}/{len(data)}"
                        data = data[start:end+1]
                        status = 206
                route.fulfill(status=status, content_type=typ, body=data, headers=headers)

            context.route("**/*", serve)
            def watch(page):
                page.on("pageerror", lambda error: exceptions.append(brief(error)))
                page.on("console", log)
                page.set_default_timeout(STEP_TIMEOUT)

            if pages is None:
                # Steps can continue in a new tab, so its errors count too.
                context.on("page", watch)
                return context.new_page()
            page = context.new_page()
            watch(page)
            return page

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
                console_errors = []
                page = connect(context, missing, console_errors, exceptions)
                first = page
                context.on("dialog", lambda dialog: dialog.accept("테스트" if dialog.type == "prompt" else None))
                current_step = 0
                WATCHDOG.progress(label)
                try:
                    page.goto(ORIGIN + "/" + quote(entry), timeout=5000)
                    page.wait_for_timeout(120)
                    for phase in ("initial", "after"):
                        if phase == "after":
                            if not steps:
                                break
                            for current_step, step in enumerate(steps, 1):
                                WATCHDOG.progress(f"{label} {current_step}단계")
                                page = advance(context, page, step)
                                if "click" in step:
                                    page.wait_for_timeout(60)
                                    # A link may open a new tab. Continue where the visitor would.
                                    page = context.pages[-1] if context.pages else page
                                if record:
                                    page.wait_for_timeout(180)
                            current_step = 0
                            page.wait_for_timeout(100)
                        overflow, overlap, clipped, blank = page.evaluate(LAYOUT)
                        if overflow:
                            errors.append(f"{label} {phase} 가로 넘침")
                            detail(f"{width}px 가로 넘침 · {page.evaluate(OFFENDER)}")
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
                    if current_step:
                        detail(f"{current_step}단계 {brief(json.dumps(steps[current_step-1], ensure_ascii=False))} · {brief(exc)}")
                    else:
                        detail(f"렌더 실패 · {brief(exc)}")
                    try:
                        name = f"web-{width}-{theme}-failed.png"
                        page.screenshot(path=out/name, animations="disabled", timeout=1200)
                        images.append(name)
                    except Exception:
                        pass
                finally:
                    context.close()
                    if record and first.video:
                        clip = Path(first.video.path())
                        if clip.is_file() and 4 < clip.stat().st_size <= 4000000:
                            clip.replace(out / "walkthrough.webm")
                            recorded = True
                        else:
                            clip.unlink(missing_ok=True)
                if console_errors:
                    warnings.append(f"{label} 콘솔 오류 {len(console_errors)}건")
                    detail(f"콘솔 오류 · {console_errors[0]}")
                if missing:
                    warnings.append(f"{label} 제외된 리소스 {len(missing)}개")
                if exceptions:
                    (warnings if crippled else errors).append(f"{label} JS 오류 {len(exceptions)}건")
                    detail(f"JS 오류 · {exceptions[0]}")
        # One extra visit on a wide and a narrow screen. The matrix above only looks.
        checks = []
        for width, height, budget in ((1440, 900, 13), (390, 844, 9)):
            signals = {"exceptions": [], "missing_pages": [], "served": served, "dialogs": 0, "site": (files, root)}
            context = engine.new_context(viewport={"width": width, "height": height}, offline=True,
                                         service_workers="block", accept_downloads=False)
            try:
                page = connect(context, set(), [], signals["exceptions"], signals["missing_pages"])

                def answer(dialog, signals=signals):
                    signals["dialogs"] += 1
                    dialog.accept("테스트" if dialog.type == "prompt" else None)

                page.on("dialog", answer)
                context.on("page", lambda extra: extra.close() if extra != page else None)
                checks.append(Smoke(page, ORIGIN + "/" + quote(entry), signals, budget).run())
            except Exception as exc:
                warnings.append(f"{width} · 자동 조작 미완료 ({type(exc).__name__})")
            finally:
                context.close()
        engine.close()
    smoke = list(dict.fromkeys(text for check in checks for text in check.errors))
    for text in smoke:
        detail(text)
    if crippled and smoke:
        # Missing scripts or data may be the cause, so this is not a confirmed defect.
        warnings.insert(0, "일부 파일 없이 조작함 · " + smoke[0])
        smoke = []
    note = f"{len(images)}/6 화면 · 동작 {len(steps)}개/화면 · {time.monotonic()-started:.1f}초"
    if checks:
        note += " · " + max(checks, key=lambda c: (c.controls, c.links)).report()
    if metrics and max(metrics):
        note += f" · 최대 JS 힙 {max(metrics)/1048576:.1f}MB"
    if absent:
        detail("프로젝트에 없는 파일 · " + ", ".join(absent[:5]))
        warnings.insert(0, "없는 파일 " + ", ".join(absent[:3]) + (f" 외 {len(absent)-3}개" if len(absent) > 3 else ""))
    if blocked:
        warnings.insert(0, "오프라인 검사에서 차단된 요청 " + ", ".join(blocked[:3]))
    # Screen errors keep their place. Every operation error is also in details.
    merged = errors + smoke
    return {"status": "failed" if merged else ("partial" if warnings else "passed"), "note": note,
            "errors": merged[:6], "warnings": warnings[:6], "images": images, "recorded": recorded,
            "details": details[:12],
            "interactions": {"controls": sum(c.controls for c in checks), "inputs": sum(c.inputs for c in checks),
                             "links": sum(c.links for c in checks), "complete": bool(checks) and all(c.complete for c in checks)}}


if __name__ == "__main__":
    args = json.loads(Path(sys.argv[1]).read_text())
    WATCHDOG = Watchdog(100 + 10 * len(args["steps"]))
    signal.signal(signal.SIGALRM, WATCHDOG.check)
    signal.setitimer(signal.ITIMER_REAL, 5, 5)
    print(json.dumps(run(args["files"], args["entry"], args["steps"], Path.cwd(),
                         load_assets(Path.cwd().parent / "assets", args.get("assets"))), ensure_ascii=False))
