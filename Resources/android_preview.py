"""One APK, one ephemeral AVD. stdin carries a bounded APK and allowlisted input events."""
import base64
import hashlib
import os
from pathlib import Path
import queue
import re
import secrets
import signal
import socket
import struct
import subprocess as sp
import sys
import tempfile
import threading
import time

WIDTH, HEIGHT = 720, 1440
STOP = threading.Event()
EVENTS = queue.Queue(maxsize=48)
ACK = threading.Event()


def write(data):
    sys.stdout.buffer.write(struct.pack(">I", len(data)) + data)
    sys.stdout.buffer.flush()


def state(name):
    write(b"S" + name.encode())


def gesture(line):
    try:
        return parse_gesture(line)
    except (ValueError, OverflowError):
        return None


def parse_gesture(line):
    keys = {"back": 4, "home": 3, "recent": 187, "key 36": 66, "key 51": 67,
            "key 53": 4, "key 123": 21, "key 124": 22, "key 125": 20, "key 126": 19}
    if line in keys:
        return ["input", "keyevent", str(keys[line])]
    if line.startswith("text "):
        text = base64.b64decode(line[5:], validate=True).decode()
        if re.fullmatch(r"[a-zA-Z0-9 ._@-]{1,32}", text):
            return ["input", "text", text.replace(" ", "%s")]
    parts = line.split()
    if len(parts) in (3, 6) and parts[0] in ("tap", "swipe"):
        values = [float(x) for x in parts[1:]]
        if not all(0 <= x <= 1 for x in values[:4]):
            return
        coords = [str(round(x * (size - 1))) for x, size in zip(values, [WIDTH, HEIGHT] * 2)]
        if parts[0] == "tap" and len(coords) == 2:
            return ["input", "tap", *coords]
        if parts[0] == "swipe" and len(values) == 5 and 30 <= values[4] <= 1800:
            return ["input", "swipe", *coords, str(int(values[4]))]


def receive():
    try:
        while True:
            raw = sys.stdin.buffer.readline(512)
            if not raw.endswith(b"\n") or raw == b"stop\n":
                break
            line = raw.decode().strip()
            if line == "ack":
                ACK.set()
            else:
                try:
                    EVENTS.put_nowait(line)
                except queue.Full:
                    continue
    finally:
        STOP.set()


def available_port():
    for port in range(5580, 5680, 2):
        try:
            with socket.socket() as a, socket.socket() as b:
                a.bind(("127.0.0.1", port))
                b.bind(("127.0.0.1", port + 1))
                return port
        except OSError:
            continue
    raise RuntimeError("busy")


def offline(adb):
    return (adb("shell", "settings get global wifi_on") == b"0"
            and adb("shell", "settings get global airplane_mode_on") == b"1"
            and re.search(rb"(?m)^ *Active default network: none *$", adb("shell", "dumpsys connectivity")) is not None)


def select_image(sdk):
    choices = []
    for image in (sdk / "system-images").glob("android-*/*/arm64-v8a"):
        level = re.fullmatch(r"android-([0-9]{1,3})(?:[.]([0-9]{1,3}))?", image.parent.parent.name)
        if not level or int(level[1]) < 30 or image.parent.name not in ("default", "google_apis"):
            continue
        if (image / "system.img").is_file():
            choices.append((int(level[1]), int(level[2] or 0), image))
    return max(choices)[2] if choices else None


def newest_frame(buf, marker):
    end = buf.rfind(marker)
    if end < 0:
        return None
    prev = buf.rfind(marker, 0, end)
    frame = bytes(buf[prev + len(marker) if prev >= 0 else 0:end])
    del buf[:end + len(marker)]
    return frame


def preview(root, sdk, apk):
    name = "Relay" + secrets.token_hex(6)
    image = select_image(sdk)
    if not image:
        return state("sdk")
    avd = root / (name + ".avd")
    avd.mkdir()
    (root / (name + ".ini")).write_text(f"path={avd}\ntarget={image.parent.parent.name}\n")
    (avd / "config.ini").write_text(f"""AvdId={name}
abi.type=arm64-v8a
hw.cpu.arch=arm64
hw.cpu.ncore=2
hw.ramSize=2560
hw.lcd.density=320
hw.lcd.width={WIDTH}
hw.lcd.height={HEIGHT}
hw.keyboard=no
hw.camera.back=none
hw.camera.front=none
hw.gpu.enabled=yes
hw.gpu.mode=auto
disk.dataPartition.size=4294967296
image.sysdir.1={image.relative_to(sdk)}/
tag.id={image.parent.name}
""")
    port = available_port()
    env = dict(HOME=str(Path.home()), PATH="/usr/bin:/bin", ANDROID_HOME=str(sdk),
               ANDROID_SDK_ROOT=str(sdk), ANDROID_AVD_HOME=str(root), ANDROID_USER_HOME=str(root))
    args = dict(env=env, stdin=sp.DEVNULL, stderr=sp.DEVNULL)
    client = [sdk / "platform-tools/adb", "-s", f"emulator-{port}"]
    def adb(*cmd, timeout=10):
        return sp.run(client + list(cmd), stdout=sp.PIPE, timeout=timeout, **args).stdout.strip()
    def owned():
        return proc.poll() is None and adb("emu", "avd", "name").splitlines()[:1] == [name.encode()]
    state("boot")
    proc = sp.Popen([sdk / "emulator/emulator", "-avd", name, "-no-window", "-no-snapshot",
                     "-no-audio", "-no-metrics", "-no-boot-anim", "-gpu", "swiftshader_indirect",
                     "-port", str(port)], stdout=sp.DEVNULL, start_new_session=True, **args)
    feed = None
    try:
        deadline = time.monotonic() + 110
        while not STOP.wait(.45):
            if proc.poll() is not None or time.monotonic() > deadline:
                return state("bootFail")
            if adb("shell", "getprop", "sys.boot_completed") == b"1" and owned():
                break
        if STOP.is_set():
            return
        state("install")
        adb("shell", "cmd connectivity airplane-mode enable; svc wifi disable; svc data disable; settings put system screen_off_timeout 1800000; settings put system accelerometer_rotation 0; settings put system user_rotation 0")
        for _ in range(20):
            if STOP.wait(.4) or not owned():
                return
            if offline(adb):
                break
        else:
            return state("networkFail")
        def packages():
            return set(adb("shell", "pm", "list", "packages", "-3").splitlines())
        before = packages()
        if not owned() or b"Success" not in adb("install", str(apk), timeout=60):
            return state("installFail")
        added = list(packages() - before)
        if len(added) != 1 or not re.fullmatch(rb"package:[A-Za-z0-9_.]+", added[0]):
            return state("installFail")
        package = added[0][8:].decode()
        resolved = adb("shell", "cmd", "package", "resolve-activity", "--brief", "-a",
                       "android.intent.action.MAIN", "-c", "android.intent.category.LAUNCHER", package)
        component = resolved.decode().splitlines()[-1] if resolved else ""
        if not re.fullmatch(re.escape(package) + r"/[A-Za-z0-9_.]+", component):
            return state("launchFail")
        def launch():
            if STOP.is_set() or not owned() or not offline(adb):
                return False
            result = adb("shell", "am", "start", "-W", "-n", component, timeout=15)
            return b"Status: ok" in result
        if not launch():
            return state("launchFail")
        if not owned():
            return
        def control():
            try:
                while not STOP.is_set() and proc.poll() is None:
                    try:
                        event = EVENTS.get(timeout=.3)
                    except queue.Empty:
                        continue
                    if not owned():
                        break
                    command = gesture(event)
                    if command:
                        adb("shell", *command)
                    elif event == "app":
                        launch()
            finally:
                STOP.set()
        threading.Thread(target=control, daemon=True).start()
        marker = secrets.token_hex(16).encode()
        fmt = "-j" if adb("exec-out", "screencap", "-j").startswith(b"\xff\xd8") else "-p"
        script = "while true; do screencap " + fmt + " || exit; printf " + marker.decode() + "; sleep 0.015; done"
        feed = sp.Popen(client + ["shell", "-T", script], stdout=sp.PIPE, **args)
        threading.Thread(target=lambda: (STOP.wait(), feed.terminate()), daemon=True).start()
        ACK.set()
        last = b""
        buf = bytearray()
        while proc.poll() is None and not STOP.is_set():
            chunk = feed.stdout.read1(65536)
            if not chunk:
                break
            buf.extend(chunk)
            if len(buf) > 5000000:
                return state("frameFail")
            frame = newest_frame(buf, marker)
            if frame is None:
                continue
            if frame != last and ACK.is_set() and frame.startswith((b"\xff\xd8", b"\x89PNG")):
                ACK.clear()
                write(b"F" + frame)
                last = frame
    finally:
        STOP.set()
        if feed:
            feed.terminate()
            try:
                feed.wait(timeout=4)
            except sp.TimeoutExpired:
                feed.kill()
                feed.wait()
        if proc.poll() is None:
            os.killpg(proc.pid, signal.SIGTERM)
            try:
                proc.wait(timeout=6)
            except sp.TimeoutExpired:
                os.killpg(proc.pid, signal.SIGKILL)
                proc.wait()


def main():
    line = sys.stdin.buffer.readline(128).split()
    if len(line) != 2 or not 0 < int(line[0]) <= 32 << 20:
        return state("invalid")
    data = sys.stdin.buffer.read(int(line[0]))
    if len(data) != int(line[0]) or hashlib.sha256(data).hexdigest().encode() != line[1]:
        return state("invalid")
    roots = [Path.home() / ".local/share/lidrelay-preview/sdk", Path.home() / "Library/Android/sdk"]
    sdk = next((r.resolve() for r in roots if (r/"emulator/emulator").is_file() and (r/"platform-tools/adb").is_file()), None)
    if not sdk:
        return state("sdk")
    for sig in (signal.SIGHUP, signal.SIGTERM):
        signal.signal(sig, lambda *_: STOP.set())
    threading.Thread(target=receive, daemon=True).start()
    with tempfile.TemporaryDirectory(prefix="lidrelay-preview-") as temp:
        apk = Path(temp) / "test.apk"
        apk.write_bytes(data)
        preview(Path(temp), sdk, apk)


if __name__ == "__main__":
    try:
        main()
    except Exception:
        state("failed")
