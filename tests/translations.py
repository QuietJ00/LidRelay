"""Every Korean text on the screen needs an English one, and has to go through the lookup."""
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
KOREAN = re.compile("[가-힣]")
STRING = re.compile(r'"((?:[^"\\]|\\.)*)"')
# Text that is matched, sent to an AI or the name of a site, never a label.
OTHER = {"주", "ai 검토 완료", "필요", "오류", "검토", "성공", "진행", "네이버 모바일 홈", "네이버 PC 홈",
         "\\n[실행 계획 · 원래 요청과 권한 범위 유지]", "설치 확인 실패"}
# SwiftUI looks up a literal by itself, but shows a String value as it is.
PLAIN = re.compile(r"\b(?:Text|Label)\((?:verbatim: *)?(?:error|issue|message|errorText|scopedError|failure|"
                   r"actionError|msg|\w+\.(?:problem|issue|error))[,)]")

# One branch of a choice is a String, so SwiftUI does not look up the literal in the other branch.
# "title" is a LocalizedStringKey where it is used this way.
MIXED = re.compile(r'\b(?:Text|Label|help|accessibilityLabel|Button)\((?!verbatim|tr\()[^"]*\? *"[^"]*[가-힣][^"]*" *: *'
                   r'(?!tr\(|title\b)[a-z][\w.]*[(,)]|labelWithString: *"[^"]*[가-힣]')
assert MIXED.search('Text(a.isEmpty ? "선택" : name(a))') and MIXED.search('.help(a ? "선택" : a.name)')
assert not MIXED.search('Text(a ? "선택" : "없음")') and not MIXED.search('Text(tr(a ? "선택" : name))')


def table(language):
    text = (ROOT / f"Resources/{language}.lproj/Localizable.strings").read_text()
    return dict(re.findall(r'^"((?:[^"\\]|\\.)*)"\s*=\s*"((?:[^"\\]|\\.)*)";', text, re.M))


def main():
    english, problems = table("en"), []
    for path in sorted(ROOT.glob("*.swift")):
        for number, line in enumerate(path.read_text().splitlines(), 1):
            line = re.sub(r"(^|\s)//.*", "", line)
            place = f"{path.name}:{number}"
            if PLAIN.search(line):
                problems.append(f"{place}: shown without tr(): {line.strip()[:90]}")
            if MIXED.search(line):
                problems.append(f"{place}: a String shown without tr(): {line.strip()[:90]}")
            if '#"' in line:
                continue
            for found in STRING.finditer(line):
                text = found[1]
                if not KOREAN.search(text) or "\\(" in text:
                    continue
                if text not in english and text not in OTHER:
                    problems.append(f"{place}: no English text: {text[:90]}")
                joined = re.search(r"\+\s*$", line[:found.start()]) or re.match(r"\s*\+", line[found.end():])
                if joined:
                    problems.append(f"{place}: joined without tr(): {text[:90]}")
    assert not problems, "\n" + "\n".join(problems)
    print("PASS translations")


main()
