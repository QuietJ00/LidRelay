"""Required review evidence for a PR, and a final check before packaging."""
import json
import os
from pathlib import Path
import plistlib
import re
import subprocess
import sys

FIELDS = ("Risks", "Regression", "AI behavior", "UI paths", "Layout", "Recovery", "Compatibility", "Privacy")
CHECKS = {"Release review", "Independent review", "Secrets and privacy", "macOS tests and both builds"}
REPO = "QuietJ00/LidRelay"


def review(body, sha):
    # Never interpret PR text as code or include it in Actions log commands.
    body = re.sub(r"<!--.*?(?:-->|\Z)", "", body or "", flags=re.S)
    lines = [line.strip() for line in body.splitlines()]
    errors = []
    if (not re.fullmatch(r"[a-f0-9]{40}", sha)
            or [line for line in lines if line.startswith("Review SHA:")] != ["Review SHA: " + sha]):
        errors.append("Set Review SHA to the current 40-character PR head.")
    seen = set()
    for field in FIELDS:
        pattern = re.compile(r"- \[([ xX])\] " + field + r":\s*(.*)")
        entries = [m.groups() for line in lines if (m := pattern.fullmatch(line))]
        if len(entries) != 1 or entries[0][0] == " ":
            errors.append(f"{field} needs exactly one checked entry.")
            continue
        value = " ".join(entries[0][1].casefold().split())
        if (len(re.findall(r"\w", value)) < 12 or value in seen or value.startswith("pending review")
                or re.search(r"(?<![a-z])(todo|tbd|fixme|lorem ipsum|추후 작성|검토 예정|미작성)(?![a-z])", value)):
            errors.append(f"Provide specific evidence for {field}.")
        seen.add(value)
    return errors


def translations():
    catalogs = {}
    for lang in ("ko", "en"):
        path = Path(f"Resources/{lang}.lproj/Localizable.strings")
        catalog = catalogs[lang] = {}
        for n, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            if not line.strip() or line.lstrip().startswith("//"):
                continue
            pair = re.fullmatch(r'\s*("(?:[^"\\]|\\.)*")\s*=\s*("(?:[^"\\]|\\.)*");\s*', line)
            if not pair:
                raise SystemExit(f"{path}:{n} invalid localization entry")
            key, value = map(json.loads, pair.groups())
            # Preserve ordered Foundation format arguments, including their widths.
            fmt = r"%(?:\d+\$)?[-+ #0]*\d*(?:\.\d+)?(?:hh|ll|[hlztjL])?[@diufFeEgGxXoscCp%]"
            if key in catalog or not value.strip() or re.findall(fmt, key) != re.findall(fmt, value):
                raise SystemExit(f"{path}:{n} duplicate key, empty value or mismatched placeholders")
            catalog[key] = value
    # The Korean source string is the fallback for entries with only an English translation.
    required = set(catalogs["ko"])
    for source in Path(".").glob("*.swift"):
        for key in re.findall(r'\btr\(\s*("(?:[^"\\]|\\.)*")\s*\)', source.read_text(encoding="utf-8")):
            if "\\(" not in key:
                required.add(json.loads(key))
    if required - catalogs["en"].keys():
        raise SystemExit("Missing English translations: " + repr(sorted(required - catalogs["en"].keys())))


def wiring():
    """A test that no check runs protects nothing, and both parts of a release carry one version."""
    used = "".join(Path(p).read_text(encoding="utf-8") for p in ("check.sh", "build.sh", ".github/workflows/verify.yml"))
    unused = [p.name for p in sorted(Path("tests").iterdir()) if p.suffix in (".py", ".swift") and p.name not in used]
    if unused:
        raise SystemExit("Tests that no check runs: " + ", ".join(unused))
    with open("Info.plist", "rb") as f:
        version = plistlib.load(f)["CFBundleShortVersionString"]
    for name in ("Cargo.toml", "Cargo.lock"):
        text = Path("runner", name).read_text(encoding="utf-8")
        found = re.search(r'name = "lidrelay-runner"\nversion = "([^"]+)"', text)
        if not found or found[1] != version:
            raise SystemExit(f"runner/{name} and Info.plist name different versions")
    if f"**{'.'.join(version.split('.')[:2])}" not in Path("README.md").read_text(encoding="utf-8"):
        raise SystemExit(f"README.md does not describe {version}")


def self_test():
    sha = "a" * 40
    lines = Path(".github/pull_request_template.md").read_text().splitlines()
    template = "\n".join(lines)
    body = re.sub(r"<!--.*?-->", "", template, flags=re.S).replace("Review SHA:", "Review SHA: " + sha)
    for i, field in enumerate(FIELDS):
        body = body.replace(f"- [ ] {field}:", f"- [x] {field}: 검토 항목 {i}의 실패 경로와 복구 확인")
    if review(body.replace("검토 항목 0의 실패 경로와 복구 확인", "Tested pending sends after offline restart"), sha):
        raise SystemExit("Valid recovery evidence rejected")
    if review(body.replace("\n", "\r\n"), sha) or not review(template, sha):
        raise SystemExit("PR template is out of sync with review rules")
    for invalid in (None, body.replace(sha, "b" * 40), body + "\nReview SHA: " + sha,
                    body.replace("[x]", "[ ]", 1), body.replace("검토 항목 0", "TODO"),
                    body.replace("검토 항목 0", "검토 항목 1"), "<!--" + body + "-->", "<!--" + body,
                    body + "\n- [x] Layout: another entry"):
        if not review(invalid, sha):
            raise SystemExit("Invalid review evidence was accepted")
    for field in FIELDS:
        if not review(body.replace(f"- [x] {field}:", ""), sha):
            raise SystemExit("Missing field was accepted")
    test_preflight(sha, body)
    translations()
    wiring()
    print("PASS review rules, PR template, test wiring, versions and localizations")


def command(*args):
    return subprocess.check_output(args, text=True).strip()


def api(endpoint):
    return json.loads(command("gh", "api", f"repos/{REPO}/{endpoint}"))


def preflight(number):
    if not re.fullmatch("[1-9][0-9]*", number):
        raise SystemExit("Expected a PR number")
    pr = api("pulls/" + number)
    errors = review(pr["body"], pr["head"]["sha"])
    if not pr["merged"] or pr["base"]["ref"] != "main":
        errors.append("The reviewed PR must be merged into main.")
    main = api("commits/main")
    if (main["sha"] != pr["merge_commit_sha"] or command("git", "rev-parse", "HEAD") != main["sha"]
            or command("git", "status", "--porcelain")
            or main["commit"]["tree"]["sha"] != api("commits/" + pr["head"]["sha"])["commit"]["tree"]["sha"]):
        errors.append("Package only a clean, current main with the reviewed source tree.")
    checks = json.loads(command("gh", "pr", "checks", number, "--repo", REPO, "--json", "name,state"))
    for name in sorted(CHECKS):
        if [c["state"] for c in checks if c["name"] == name] != ["SUCCESS"]:
            errors.append(f"Missing or unsuccessful check: {name}")
    if errors:
        raise SystemExit("\n".join(errors))
    return main["sha"]


def test_preflight(sha, body):
    # Keep the packaging guard test offline, including checks for stale green results.
    from unittest.mock import patch
    merged = "b" * 40
    checks = [{"name": name, "state": "SUCCESS"} for name in CHECKS]
    pr = {"body": body, "head": {"sha": sha}, "merged": True,
          "base": {"ref": "main"}, "merge_commit_sha": merged}
    main = {"sha": merged, "commit": {"tree": {"sha": "tree"}}}
    repository = {"pulls/1": pr, "commits/main": main, "commits/" + sha: main}
    with patch.dict(globals(), api=repository.__getitem__):
        for ok, dirty, states, tree in [
                (True, "", checks, "tree"),
                (False, " M Panel.swift", checks, "tree"),
                (False, "", checks, "other"),
                (False, "", checks[1:], "tree"),
                (False, "", checks + checks[:1], "tree"),
                (False, "", [dict(checks[0], state="FAILURE")] + checks[1:], "tree")]:
            repository["commits/" + sha] = {"commit": {"tree": {"sha": tree}}}
            replies = iter([merged, dirty, json.dumps(states)])
            with patch.dict(globals(), command=lambda *args: next(replies)):
                try:
                    preflight("1")
                except SystemExit:
                    if ok:
                        raise
                else:
                    if not ok:
                        raise SystemExit("Release preflight accepted an invalid build")


if __name__ == "__main__":
    if sys.argv[1:] == ["pr"]:
        pr = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text())["pull_request"]
        problems = review(pr["body"], pr["head"]["sha"])
        if problems:
            raise SystemExit("\n".join(problems))
        print("PASS release review evidence for", pr["head"]["sha"])
    elif sys.argv[1:] == ["test"]:
        self_test()
    elif len(sys.argv) == 3 and sys.argv[1] == "preflight":
        print("PASS release preflight", preflight(sys.argv[2]))
    else:
        raise SystemExit("Usage: release_check.py test | pr | preflight PR_NUMBER")
