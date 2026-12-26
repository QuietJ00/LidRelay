"""Opt-in worker for a disposable, isolated CI machine. Never run untrusted projects on a personal host."""
from pathlib import Path, PurePosixPath
import argparse
import json
import os
import platform
import re
import resource
import shutil
import signal
import subprocess
import tempfile
import time
import sys


class Unavailable(Exception):
    pass


def simulator():
    raw = subprocess.check_output(["xcrun", "simctl", "list", "devices", "available", "-j"], timeout=30)
    for runtime, devices in sorted(json.loads(raw)["devices"].items(), reverse=True):
        if ".iOS-" in runtime:
            for device in devices:
                if device["name"].startswith("iPhone") and device["isAvailable"]:
                    return device["udid"], device["state"] == "Booted"
    raise Unavailable("iPhone 시뮬레이터 필요")


def choose(target, root):
    if target == "swift" and not (root/"Package.swift").is_file():
        raise Unavailable("Swift 패키지 필요")
    if target in ("ios", "macos"):
        projects = sorted(root.glob("*.xcodeproj"))
        if target == "macos" and not projects and (root/"Package.swift").exists():
            return [["swift","test","--disable-automatic-resolution"]]
        if not projects and not (root/"Package.swift").exists():
            raise Unavailable("Xcode 프로젝트 또는 Swift 패키지 필요")
        scheme = os.environ.get("LIDRELAY_TEST_SCHEME") or (projects[0].stem if len(projects) == 1 else "")
        if not re.fullmatch(r"[\w][\w .-]{0,90}", scheme):
            raise Unavailable("테스트 스킴 지정 필요")
        dest = "platform=macOS" if target == "macos" else "platform=iOS Simulator,id=" + simulator()[0]
        return [["xcodebuild", "test", "-scheme", scheme, "-destination", dest,
                 "-disableAutomaticPackageResolution", "CODE_SIGNING_ALLOWED=NO"]]
    if target == "android":
        serial = os.environ.get("ANDROID_SERIAL", "")
        if not re.fullmatch(r"emulator-\d+", serial):
            raise Unavailable("전용 Android 에뮬레이터 지정 필요")
        devices = subprocess.check_output(["adb", "devices"], timeout=10).decode().splitlines()[1:]
        if [row.split()[0] for row in devices if row.strip()] != [serial]:
            raise Unavailable("전용 에뮬레이터만 연결하세요.")
        return [["gradle", "--offline", "--no-daemon", "connectedAndroidTest"]]
    if target in ("node", "web", "desktop"):
        if target == "desktop" and (root/"src-tauri/Cargo.toml").exists():
            return [["cargo", "test", "--offline", "--manifest-path", "src-tauri/Cargo.toml"]]
        path = root/"package.json"
        script = json.loads(path.read_text()).get("scripts", {}).get("test") if path.exists() else None
        if not isinstance(script, str) or re.fullmatch(r"\s*(?:echo\b[^;&|]*|true|:|exit 0)(?:&&\s*exit 0\s*)?", script):
            raise Unavailable("package.json test 필요")
        return [["npm", "--offline", "test"]]
    if target == "jvm":
        return [["mvn", "-o", "test"]] if (root/"pom.xml").exists() else [["gradle","--offline","--no-daemon","test"]]
    if target == "python":
        if not list(root.rglob("test_*.py")):
            raise Unavailable("test_*.py 필요")
        return [["python3", "-B", "-m", "unittest", "discover", "-s", "tests" if (root/"tests").is_dir() else "."]]
    fixed = {
        "go": [["go","test","./..."]], "rust": [["cargo","test","--offline"]],
        "swift": [["swift","test","--disable-automatic-resolution"]],
        "dotnet": [["dotnet","test","--no-restore"]], "flutter": [["flutter","test","--no-pub"]],
        "ruby": [["bundle","exec","rake","test"]],
        "cpp": [["cmake","-S",".","-B","out"],["cmake","--build","out"],["ctest","--test-dir","out","--no-tests=error"]]}
    return fixed[target]


def test_failure(output):
    # A filtered snapshot may lack assets, signing data or dependencies.
    # Only positive evidence of failing tests should send the model back to edit code.
    if re.search(r"Compilation failed|TESTING FAILED:.*build failed|command not found|No such module|"
                 r"ModuleNotFoundError|Cannot find module|failed to load test|could not resolve|"
                 r"Testing cancelled because the build failed|AAPT: error", output, re.I):
        return False
    return bool(re.search(
        r"FAILED \(failures=[1-9]|FAIL: test_|AssertionError|XCTAssert\w* failed|"
        r"Test [Cc]ase .* failed \(|Tests:\s+[1-9]\d* failed|[1-9]\d* tests? failed|"
        r"--- FAIL: |test result: FAILED|Failures: [1-9]|[1-9]\d* failures?,|"
        r"\d+ tests? completed, [1-9]\d* failed|Failed!\s+- Failed:\s+[1-9]", output, re.I))


def executed(tool, output):
    """False when the tool succeeded without running a test, None when it does not say."""
    if re.search(r"Executed [1-9]\d* tests?|Test run with [1-9]\d* tests?|Ran [1-9]\d* tests?|Tests run: [1-9]|"
                 r"(?<![\d.])[1-9]\d* (?:tests? )?pass(?:ed|ing)|# pass [1-9]|# tests [1-9]", output, re.I):
        return True
    if tool == "go":
        return bool(re.search(r"^ok\s+(?!.*\[no tests to run\])", output, re.M))
    if tool == "cargo" or re.search(r"Ran 0 tests|Executed 0 tests|Test run with 0 tests|Tests run: 0\b|"
                                    r"(?<!\d)0 tests? (?:run|passed)|No tests found|NO-SOURCE\s*$", output, re.I):
        return False
    return None


def run_command(args, root, deadline):
    if not shutil.which(args[0]):
        raise Unavailable(args[0] + " 필요")
    with tempfile.TemporaryFile() as log:
        proc = subprocess.Popen(args, cwd=root, stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT,
                                env={**os.environ, "CI":"true", "GOPROXY":"off", "GOTOOLCHAIN":"local"},
                                start_new_session=True)
        try:
            code = proc.wait(timeout=max(1, deadline-time.monotonic()))
        finally:
            try:
                os.killpg(proc.pid, signal.SIGKILL)
            except (PermissionError, ProcessLookupError):
                if proc.poll() is None:
                    proc.kill()
            proc.wait()
        log.seek(max(0, log.tell()-16384))
        tail = log.read().decode("utf-8","replace")
        if code and os.environ.get("LIDRELAY_FIXTURE_LOG") == "1":
            print(tail[-3000:], file=sys.stderr)
        if code and args[0] == "xcodebuild" and re.search(
                r"Unable to find a destination|does not contain a scheme|not currently configured for the test action|"
                r"Found no destinations|Ineligible destinations|not configured for testing", tail, re.I):
            raise Unavailable("Xcode 대상 기기와 테스트 스킴을 확인하세요.")
        if code:
            if code in (126,127) or not test_failure(tail):
                return {"status":"partial","note":args[0]+f" 종료 코드 {code} · 빌드 환경과 의존성 확인 필요"}
            return {"status":"failed","note":args[0]+f" 종료 코드 {code}",
                    "errors":["테스트 실패 · 격리 실행 기록 확인"]}
        if executed(args[0], tail) is False:
            raise Unavailable("실행된 테스트를 확인하세요.")
    return None


def verify(packet):
    started = time.monotonic()
    target = packet["platform"]
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        for name, body in packet["files"].items():
            path = PurePosixPath(name)
            if (not path.parts or path.is_absolute() or ".." in path.parts or
                    any(part.startswith(".") for part in path.parts) or not isinstance(body,str)):
                raise ValueError("invalid snapshot")
            dest = root/path
            dest.parent.mkdir(exist_ok=True, parents=True)
            dest.write_text(body, encoding="utf-8")
        if target in ("ios","android","macos","web") and (root/target).is_dir():
            root = root/target
        commands = choose(target,root)
        for args in commands:
            failure = run_command(args, root, started+510)
            if failure:
                return failure
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    rss = usage.ru_maxrss/(1048576 if platform.system()=="Darwin" else 1024)
    cpu = usage.ru_utime+usage.ru_stime
    return {"status":"passed","note":f"{commands[-1][0]} 검사 명령 성공 · {time.monotonic()-started:.1f}초 · "
            f"자식 CPU {cpu:.1f}초 · 최대 RSS {rss:.0f}MB"}


if __name__ == "__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--isolated", required=True, action="store_true", help="Confirm this is a disposable CI worker")
    parser.add_argument("snapshot", type=Path)
    args=parser.parse_args()
    try:
        report=verify(json.loads(args.snapshot.read_text()))
    except Unavailable as exc:
        report={"status":"skipped","note":str(exc)}
    except (OSError, ValueError, KeyError, subprocess.SubprocessError):
        report={"status":"skipped","note":"도구·프로젝트 설정 또는 제한 시간 확인"}
    print(json.dumps(report,ensure_ascii=False))
