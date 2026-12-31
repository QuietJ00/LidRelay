"""Host-owned Android build. Invoked in an empty, private scratch directory with python -I."""
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import stat
import sys
import tempfile

# Google repository2-3.xml, pinned by exact release. Never execute project-provided installers.
PACKAGES = {
    35: [
        ("platform-35_r02.zip", "0988cacad01b38a18a47bac14a0695f246bc76c1b06c0eeb8eb0dc825ab0c8e0", "platforms/android-35"),
        ("build-tools_r34-macosx.zip", "76bf668fe037b1a69197e298ddae5633d4d7f0f41af7ed17e537c80c1ed8a6f3", "build-tools/34.0.0"),
    ],
    36: [
        ("platform-36_r02.zip", "37607369a28c5b640b3a7998868d45898ebcb777565a0e85f9acf36f29631d2e", "platforms/android-36"),
        ("build-tools_r36_macosx.zip", "04e7f3a72044de4926fa038fa0e251a37bba1e1c3fb8beab6f8401bfd9eb4bf3", "build-tools/36.0.0"),
    ],
}


def install(root, api):
    root.mkdir(mode=0o700, exist_ok=True)
    if root.resolve() != root or root.stat().st_mode & 0o077:
        raise ValueError("SDK directory")
    with tempfile.TemporaryDirectory(dir=root) as tmp:
        stage = Path(tmp)
        for name, digest, destination in PACKAGES[api]:
            archive = stage / name
            subprocess.run(["/usr/bin/curl", "-q", "-fsSL", "--proto", "=https", "--proto-redir",
                            "=https", "--max-time", "180", "--max-filesize", "210000000",
                            "-o", archive, "https://dl.google.com/android/repository/" + name], check=True)
            if hashlib.sha256(archive.read_bytes()).hexdigest() != digest:
                raise ValueError("SDK checksum")
            unpack = stage / "extract"
            subprocess.run(["/usr/bin/ditto", "-x", "-k", archive, unpack], check=True)
            source, = unpack.iterdir()
            target = stage / "sdk" / destination
            target.parent.mkdir(parents=True)
            source.rename(target)
            unpack.rmdir()
        replace_sdk(stage, root / str(api))


def replace_sdk(stage, destination):
    previous = stage / "incomplete"
    if destination.is_symlink():
        raise ValueError("SDK link")
    if destination.exists():
        if not destination.is_dir():
            raise ValueError("SDK path")
        destination.rename(previous)
    try:
        (stage / "sdk").rename(destination)
    except OSError:
        if previous.exists():
            previous.rename(destination)
        raise


# No project file, URL, repository, plugin or user setting participates in the online step.
PROFILE = r'''
(version 1)
(deny default)
(import "dyld-support.sb")
(allow sysctl-read mach-lookup process-fork file-read-metadata)
(allow file-read* file-map-executable process-exec
    (subpath "/System") (subpath "/usr/bin") (subpath "/usr/lib") (subpath "/bin")
    (subpath "/Library/Java") (subpath "/private/etc") (subpath "/dev")
    (subpath (param "JAVA")) (subpath (param "GRADLE")) (subpath (param "SDK"))
    (subpath (param "WORK")))
(allow file-write* (subpath (param "WORK")) (literal "/dev/null"))
(allow signal (target self))
(allow network-bind network-inbound network-outbound (local ip "localhost:*") (remote ip "localhost:*"))
'''


def build(sdk, api, compat):
    stage = Path.cwd().resolve()
    work = stage / "work"
    work.mkdir()
    tools = "36.0.0" if api == 36 else "34.0.0"
    gradle, java = [next((p.resolve() for prefix in ("/opt/homebrew", "/usr/local")
                         if (p := Path(prefix) / "opt" / item).is_dir()), None)
                    for item in ("gradle@8", "openjdk@17")]
    if not java or not gradle:
        sys.exit(23)
    env = dict(HOME=str(work), JAVA_HOME=str(java / "libexec/openjdk.jdk/Contents/Home"),
               GRADLE_USER_HOME=str(work / "gradle"), ANDROID_HOME=str(sdk),
               ANDROID_USER_HOME=str(work / "android"), TMPDIR=str(work), LANG="en_US.UTF-8",
               PATH="/usr/bin:/bin", GRADLE_OPTS=f"-Duser.home={work} -Djava.io.tmpdir={work}")
    cmd = [str(gradle / "bin/gradle"), "--no-daemon", "--max-workers=3",
           "-Pandroid.builder.sdkDownload=false", "-Pkotlin.compiler.execution.strategy=in-process",
           "-Dorg.gradle.java.installations.auto-download=false",
           "-Dorg.gradle.java.installations.auto-detect=false",
           f"-Dorg.gradle.jvmargs=-Xmx1536m -Duser.home={work} -Djava.io.tmpdir={work}"]
    seed = work / "seed"
    (seed / "src/main/java").mkdir(parents=True)
    (seed / "settings.gradle.kts").write_text("""
pluginManagement { repositories { google(); mavenCentral(); gradlePluginPortal() } }
dependencyResolutionManagement { repositories { google(); mavenCentral() } }
rootProject.name = "AndroidSeed"
""")
    plugin = "8.10.1" if api == 36 else "8.6.1"
    (seed / "build.gradle.kts").write_text(f"""
plugins {{
    id("com.android.application") version "{plugin}"
    id("org.jetbrains.kotlin.android") version "1.9.24"
}}
android {{
    namespace = "org.lidrelay.seed"
    compileSdk = {api}
    buildToolsVersion = "{tools}"
    defaultConfig {{ minSdk = 26 }}
    compileOptions {{ sourceCompatibility = JavaVersion.VERSION_17; targetCompatibility = JavaVersion.VERSION_17 }}
    kotlinOptions {{ jvmTarget = "17" }}
}}
""")
    (seed / "src/main/AndroidManifest.xml").write_text("<manifest><application/></manifest>")
    (seed / "src/main/java/Seed.kt").write_text("class Seed")
    subprocess.run(cmd + ["assembleDebug"], env=env, cwd=seed, check=True)
    project = work / "project"
    project.mkdir()
    for name, text in json.loads((stage / "input.json").read_text()).items():
        if not re.fullmatch(r"[A-Za-z0-9_.@+ /\u0080-\uffff-]+", name) or any(
                c in ("", ".", "..") for c in name.split("/")):
            raise ValueError("path")
        path = project / name
        path.parent.mkdir(parents=True, exist_ok=True)
        with path.open("x") as f:
            f.write(text)
    if compat:
        script = project / "app/build.gradle.kts"
        text, count = re.subn(r"(?m)^(\s*compileSdk\s*=\s*)35\s*$",
                              r'\g<1>36\n    buildToolsVersion = "36.0.0"', script.read_text())
        if count != 1:
            sys.exit(24)
        script.write_text(text.replace('id("com.android.application") version "8.6.1"',
                                       'id("com.android.application") version "8.10.1"'))
    # The offline build receives a disposable cache and a distinct debug key.
    shutil.rmtree(work / "android", ignore_errors=True)
    sandbox = ["/usr/bin/sandbox-exec"]
    for key, value in (("JAVA", java), ("GRADLE", gradle), ("SDK", sdk), ("WORK", work)):
        sandbox.extend(["-D", f"{key}={value}"])
    sandbox.extend(["-p", PROFILE])
    subprocess.run(sandbox + cmd + ["--offline", ":app:assembleDebug"], env=env, cwd=project, check=True)
    verified = stage / "verified.apk"
    snapshot(work, verified)
    # Only the trusted signer receives the read-only snapshot.
    verifier = sandbox[:-1] + [PROFILE + '\n(allow file-read* (literal (param "APK")))']
    verifier[1:1] = ["-D", f"APK={verified}"]
    env.update(HOME=str(stage), TMPDIR=str(stage))
    subprocess.run(verifier + [str(sdk / "build-tools" / tools / "apksigner"), "verify", str(verified)],
                   env=env, cwd=stage, check=True)


def snapshot(work, verified):
    # Walk beneath the private parent, never through links left by a build script.
    flags = os.O_RDONLY | os.O_NOFOLLOW | os.O_DIRECTORY
    fd = os.open(work, flags)
    try:
        for component in "project/app/build/outputs/apk/debug".split("/"):
            child = os.open(component, flags, dir_fd=fd)
            os.close(fd)
            fd = child
        name, = [n for n in os.listdir(fd) if n.endswith(".apk")]
        with os.fdopen(os.open(name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=fd), "rb") as f:
            meta = os.fstat(f.fileno())
            if not stat.S_ISREG(meta.st_mode) or not 0 < meta.st_size <= 32 << 20:
                sys.exit(25)
            data = f.read(meta.st_size + 1)
            if len(data) != meta.st_size:
                sys.exit(25)
            with verified.open("xb") as out:
                out.write(data)
    finally:
        os.close(fd)


if __name__ == "__main__":
    root, version, mode = sys.argv[1:]
    api = int(version)
    sdk = Path(root)
    if mode == "install":
        install(sdk.parent, api)
    build(sdk, api, mode == "compat")
