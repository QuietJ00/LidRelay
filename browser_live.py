"""One disposable Chromium page. Neither the viewer nor SSH owns the job."""
import hashlib
import os
from pathlib import Path
import re
import secrets
import select
import socket
import struct
import subprocess
import sys
import time

BASE = Path(__file__).resolve().parent
CLOCK = time.monotonic


def address(job):
    digest = hashlib.sha256(os.fsencode(job.resolve())).hexdigest()[:32]
    return Path("/tmp") / ("lr-web-" + digest)


def directory(job):
    root = address(job)
    root.mkdir(mode=0o700, exist_ok=True)
    info = root.lstat()
    if info.st_uid != os.getuid() or info.st_mode != 0o40700:
        raise PermissionError("private directory required")
    return root


def packet(data):
    return struct.pack(">I", len(data)) + data


def complete_frames(buffer, data):
    buffer.extend(data)
    while len(buffer) >= 4:
        size = int.from_bytes(buffer[:4], "big")
        if not 1 <= size <= 4001024:
            raise ConnectionError()
        if len(buffer) < size + 4:
            return
        yield bytes(buffer[:size+4])
        del buffer[:size+4]


def relay(run):
    if not re.fullmatch(r"dev-[0-9]{8}-[0-9]{6}-[a-f0-9]{6}", run):
        return
    job = BASE / "runs" / run
    # Only look for an existing job. Never create a socket or start an action here.
    root = address(job)
    while job.is_dir():
        if select.select([0], [], [], .2)[0] and not os.read(0, 4096):
            return
        if not root.exists():
            continue
        linked = False
        with socket.socket(socket.AF_UNIX) as peer:
            try:
                peer.settimeout(2)
                peer.connect(str(directory(job) / "link"))
                linked = True
                buffer = bytearray()
                while True:
                    ready = select.select([0, peer], [], [], 8)[0]
                    if not ready:
                        break
                    if 0 in ready:
                        data = os.read(0, 4096)
                        if not data:
                            return
                        peer.sendall(data)
                    if peer in ready:
                        data = peer.recv(65536)
                        if not data:
                            break
                        for record in complete_frames(buffer, data):
                            sys.stdout.buffer.write(record)
                            sys.stdout.buffer.flush()
            except (ConnectionError, FileNotFoundError, TimeoutError, socket.timeout):
                pass
            if not linked:
                continue
            sys.stdout.buffer.write(packet(b"reset"))
            sys.stdout.buffer.flush()


class Live:
    def __init__(self, job):
        self.root = directory(job)
        self.server = socket.socket(socket.AF_UNIX)
        self.server.setblocking(False)
        self.peer = self.encoder = None
        self.manual = self.paused = False

    def disconnect(self):
        if self.encoder:
            self.encoder.kill()
            self.encoder.wait()
            self.encoder = None
        if self.peer:
            self.peer.close()
            self.peer = None
        if self.manual:
            self.paused = True
        self.manual = False

    def __enter__(self):
        link = str(self.root / "link")
        try:
            self.server.bind(link)
        except OSError:
            # A killed worker can leave a stale socket. Never evict a live one.
            with socket.socket(socket.AF_UNIX) as probe:
                probe.settimeout(.2)
                try:
                    probe.connect(link)
                except ConnectionRefusedError:
                    os.unlink(link)
                    self.server.bind(link)
                else:
                    raise RuntimeError("browser already active")
        self.server.listen(1)
        return self

    def __exit__(self, *args):
        self.disconnect()
        self.server.close()
        (self.root / "link").unlink(missing_ok=True)
        try:
            self.root.rmdir()
        except OSError:
            pass

    def accept(self):
        if self.peer or not select.select([self.server], [], [], 0)[0]:
            return
        self.peer, _ = self.server.accept()
        self.peer.settimeout(.8)
        self.pending = b""
        self.session = secrets.token_hex(12)
        self.frame = 0
        self.ack = True
        self.last = 0
        self.shots = {}

    def send(self, page, index, total):
        if not self.peer or not self.ack or CLOCK() - self.last < 1/30:
            return
        self.last = CLOCK()
        image = page.screenshot(type="jpeg", quality=82, timeout=1600)
        check_page(page)
        if not self.encoder:
            self.encoder = subprocess.Popen([BASE / "web-encoder"], stdin=subprocess.PIPE,
                                            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        proc = self.encoder
        proc.stdin.write(packet(image))
        proc.stdin.flush()
        if not select.select([proc.stdout], [], [], 2.5)[0]:
            raise TimeoutError()
        size = int.from_bytes(proc.stdout.read(4), "big")
        if not 0 < size <= 4000000:
            raise ConnectionError()
        video = proc.stdout.read(size)
        if len(video) != size:
            raise ConnectionError()
        self.frame += 1
        mode = "manual" if self.manual else "paused" if self.paused else "auto"
        meta = f"{self.session} {self.frame} {mode} {index} {total}\n".encode()
        self.shots[self.frame] = (self.last, page.url, page.viewport_size, mode, image if self.manual else None)
        self.shots.pop(self.frame - 8, None)
        self.peer.sendall(packet(meta + video))
        self.ack = False

    def poll(self, page):
        if not self.peer:
            return
        if not self.ack and CLOCK() - self.last > 3:
            raise TimeoutError()
        if not select.select([self.peer], [], [], 0)[0]:
            return
        data = self.peer.recv(4096)
        if not data or len(data) + len(self.pending) > 8192:
            raise ConnectionError()
        self.pending += data
        while b"\n" in self.pending:
            line, self.pending = self.pending.split(b"\n", 1)
            fields = line.decode("ascii").split()
            if len(fields) < 3 or fields[0] != self.session:
                continue
            _, number, action, *args = fields
            if action == "stop":
                raise SystemExit(81)
            if action == "ack" and number == str(self.frame):
                self.ack = True
                continue
            shot = self.shots.get(int(number))
            if not shot or (page.url, page.viewport_size) != shot[1:3]:
                continue
            if action not in ("take", "resume") and CLOCK()-shot[0] > .7:
                continue
            if action == "take" and not self.manual:
                self.manual, self.paused = True, False
            elif action == "resume" and (self.manual or self.paused):
                self.manual = self.paused = False
            elif self.manual and shot[3] == "manual" and action in ("up", "down"):
                page.mouse.wheel(0, 320 if action == "down" else -320)
            elif self.manual and shot[3] == "manual" and action == "click" and len(args) == 2:
                x, y = map(int, args)
                if 0 <= x < 1280 and 0 <= y < 720 and page.screenshot(type="jpeg", quality=82) == shot[4]:
                    check_page(page)
                    page.mouse.click(x, y)
            else:
                continue
            self.shots.clear()


def check_page(page):
    if page.is_closed() or len(page.context.pages) != 1 or page.url.split("#")[0] != "about:blank":
        raise RuntimeError("navigation blocked")
    if page.locator('input[type=password],input[autocomplete*=password],input[autocomplete=one-time-code]').count():
        raise SystemExit(82)


def execute(page, steps, job):
    # Poll instead of blocking on a locator so stop and handoff work during waits.
    with Live(job) as view:
        deadline = CLOCK() + 60
        for index, step in enumerate([*steps, None]):
            remaining = 4.0
            # A short check can finish between two viewer polls.
            grace = CLOCK() + (.40 if step is None else 0)
            while True:
                start = CLOCK()
                if start > deadline:
                    raise SystemExit(83)
                check_page(page)
                try:
                    view.accept()
                    view.poll(page)
                    view.send(page, min(index+1, len(steps)), len(steps))
                except (OSError, ValueError):
                    view.disconnect()
                if not (view.manual or view.paused):
                    if step is None:
                        if CLOCK() >= grace:
                            break
                        page.wait_for_timeout(20)
                        continue
                    key = next(k for k in ("click", "fill", "wait") if k in step)
                    loc = page.locator(step[key])
                    if loc.is_visible() and (key == "wait" or loc.is_enabled()):
                        if key == "fill":
                            loc.fill(step["value"])
                        elif key == "click":
                            loc.click()
                        break
                    remaining -= CLOCK()-start + .02
                    if remaining <= 0:
                        raise RuntimeError("browser step timed out")
                page.wait_for_timeout(20)
        check_page(page)


if __name__ == "__main__":
    relay(sys.argv[1])
