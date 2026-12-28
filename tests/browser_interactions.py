"""Operate synthetic pages offline. A rendered screen alone must never count as a working page."""
import sys
import tempfile
import unicodedata
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from web_probe import run

TABS = """<div><button role=tab data-t=a>A</button><button role=tab data-t=b>B</button></div>
<section id=a>AA</section><section id=b hidden>BB</section><script>
for (const b of document.querySelectorAll('[role=tab]'))
  b.onclick = () => { for (const s of ['a','b']) document.getElementById(s).hidden = s !== b.dataset.t };</script>"""
MODAL = """<button onclick="m.hidden=false">열기</button><button onclick="q.textContent='1'">다른</button><p id=q>0</p>
<div id=m hidden style="position:fixed;inset:0;background:#fff"><button onclick="m.hidden=true">닫기</button></div>"""
# name: (files, entry, steps, status, text expected in errors or warnings, text expected in the note)
CASES = {
    "error on click": ({"index.html": "<button onclick='nope()'>저장</button>"}, "index.html", [],
                       "failed", "‘저장’ 클릭 시 JS 오류 · nope is not defined", ""),
    "broken link": ({"index.html": "<a href='missing.html'>소개</a>"}, "index.html", [], "failed", "‘소개’ 깨진 링크", ""),
    "missing anchor": ({"index.html": "<a href='#none'>가격</a>"}, "index.html", [], "failed", "‘가격’ 연결 위치 없음", ""),
    "covered control": ({"index.html": "<button onclick=\"this.textContent='k'\">아래</button><div style='position:fixed;inset:0'></div>"},
                        "index.html", [], "failed", "‘아래’ 누를 수 없음", ""),
    # A busy Mac can need seconds for the first click in a new browser.
    "slow first response": ({"index.html": "<button id=b disabled onclick=\"o.textContent='됨'\">시작</button><p id=o></p><script>setTimeout(()=>b.disabled=false,2500)</script>"},
                            "index.html", [{"click": "#b"}, {"text": "됨"}], "passed", "", ""),
    "tab that opens late": ({"index.html": "<button id=b onclick=\"setTimeout(()=>window.open('b.html'),700)\">새 창</button>", "b.html": "<p>둘째</p>"},
                            "index.html", [{"click": "#b"}, {"text": "둘째"}], "passed", "", ""),
    "request to a server": ({"index.html": "<button onclick=\"fetch('/api',{method:'POST'}).then(r=>r.json()).then(d=>o.textContent=d.a)\">저장</button><p id=o></p>"},
                            "index.html", [{"click": "button"}], "partial", "서버 요청 POST /api", ""),
    "form for a server": ({"index.html": "<form method=post action='/send'><button>보내기</button></form>"},
                          "index.html", [], "partial", "폼 전송(POST)", ""),
    "still visible beside a new tab": ({"index.html": "<p id=x>남음</p><button id=b onclick=\"setTimeout(()=>window.open('b.html'),700)\">새 창</button>", "b.html": "<p>둘째</p>"},
                                       "index.html", [{"click": "#b"}, {"hidden": "#x"}], "failed", "2단계 실패", ""),
    "still visible behind a new tab": ({"index.html": "<p id=x>남음</p><a id=a href='b.html' target=_blank>새 창</a>", "b.html": "<p>둘째</p>"},
                                       "index.html", [{"click": "#a"}, {"hidden": "#x"}], "failed", "2단계 실패", ""),
    "hidden behind a new tab": ({"index.html": "<p id=x>남음</p><a id=a href='b.html' target=_blank onclick='x.hidden=true'>새 창</a>", "b.html": "<p>둘째</p>"},
                                "index.html", [{"click": "#a"}, {"hidden": "#x"}, {"text": "둘째"}], "passed", "", ""),
    "error in a new tab": ({"index.html": "<a id=a href='b.html' target=_blank>새 창</a>", "b.html": "<p>둘째</p><script>setTimeout(()=>nope(),200)</script>"},
                           "index.html", [{"click": "#a"}, {"text": "둘째"}], "failed", "JS 오류", ""),
    "malformed link": ({"index.html": "<a href='http://[bad'>고장</a><button onclick=\"this.textContent='k'\">확인</button>"},
                       "index.html", [], "failed", "‘잘못된 링크’ 연결 위치 없음", "버튼 1개"),
    "dialog open at the start": ({"index.html": "<button onclick=\"this.textContent='k'\">아래</button><div role=dialog style='position:fixed;inset:0;background:#fff'>쿠키 안내</div>"},
                                 "index.html", [], "passed", "", "대화상자에 가려 누르지 않은 버튼 1개"),
    "error beside a missing image": ({"index.html": "<img src='logo.png' alt=x><p>x</p><script>undefinedFn()</script>"},
                                     "index.html", [], "failed", "JS 오류", ""),
    "form sent to another site": ({"index.html": "<form method=post action='https://example.com/f'><input name=n><button>보내기</button></form>"},
                                  "index.html", [], "partial", "example.com", ""),
    "search on a server": ({"index.html": "<form action='/search'><input name=q><button>찾기</button></form>"},
                           "index.html", [], "partial", "서버 경로 /search", ""),
    "button to a server page": ({"index.html": "<button onclick=\"location.href='/login'\">로그인</button>"},
                                "index.html", [], "partial", "서버 경로 /login", ""),
    "button to a missing file": ({"index.html": "<button onclick=\"location.href='gone.html'\">이동</button>"},
                                 "index.html", [], "failed", "‘이동’ 이동 대상 없음", ""),
    "form that needs a server": ({"index.html": "<form method=post action='/api'><input name=n><button>보내기</button></form>"},
                                 "index.html", [], "partial", "폼 전송(POST)", ""),
    "form that opens a page": ({"index.html": "<form action='done.html'><input name=n id=n><button id=b>검색</button></form>", "done.html": "<p>결과</p>"},
                               "index.html", [{"fill": "#n", "value": "가"}, {"click": "#b"}, {"text": "결과"}], "passed", "", ""),
    "new tab and confirm": ({"index.html": "<button id=c onclick=\"if(confirm('?'))o.textContent='확인함'\">삭제</button><p id=o></p><a id=a href='b.html' target=_blank>새 창</a>", "b.html": "<p>둘째</p>"},
                            "index.html", [{"click": "#c"}, {"text": "확인함"}, {"click": "#a"}, {"text": "둘째"}], "passed", "", ""),
    "narrow screen only": ({"index.html": "<style>#m{display:none}@media(max-width:600px){#m{display:block}}</style><button id=m onclick='openMenu()'>메뉴</button><p>x</p>"},
                           "index.html", [], "failed", "‘메뉴’ 클릭 시 JS 오류", ""),
    "input handler error": ({"index.html": "<input oninput='bad()'><p>x</p>"}, "index.html", [], "failed", "입력 시 JS 오류", ""),
    "tabs": ({"index.html": TABS}, "index.html", [], "passed", "", "버튼 2개"),
    "modal": ({"index.html": MODAL}, "index.html", [], "passed", "", "버튼 3개"),
    "dialogs are a reaction": ({"index.html": "<button onclick=\"alert('hi')\">알림</button><button onclick='print()'>인쇄</button>"},
                               "index.html", [], "passed", "", "버튼 2개"),
    "silent button": ({"index.html": "<button>구매하기</button>"}, "index.html", [], "passed", "", "반응 없는 버튼 후보 ‘구매하기’"),
    "router link": ({"index.html": "<a href='/about' onclick=\"event.preventDefault();history.pushState(0,'','/about');q.textContent='about'\">소개</a><p id=q>home</p>"},
                    "index.html", [], "passed", "", "링크 1개"),
    "form": ({"index.html": "<form onsubmit=\"event.preventDefault();r.textContent=n.value\"><input id=n required><button>보내기</button></form><p id=r></p>"},
             "index.html", [], "passed", "", "입력 1개"),
    "nested Korean paths": ({"내 사이트/index.html": "<link rel=stylesheet href='스타일 시트.css'><script src='/앱.js'></script><a href='하위/소개.html?x=1'>소개</a>",
                             "내 사이트/스타일 시트.css": "a{color:red}", "내 사이트/앱.js": "1", "내 사이트/하위/소개.html": "<h1>소개</h1>"},
                            "내 사이트/index.html", [], "passed", "", "링크 1개"),
    "decomposed names": ({"index.html": "<script src='" + unicodedata.normalize("NFD", "한글.js") + "'></script><p>x</p>", "한글.js": "1"},
                         "index.html", [], "passed", "", ""),
    "local data": ({"index.html": "<p id=o>no</p><script>fetch('d.json').then(r=>r.json()).then(d=>o.textContent=d.a)</script>", "d.json": '{"a":"yes"}'},
                   "index.html", [{"text": "yes"}], "passed", "", ""),
    "file outside the snapshot": ({"index.html": "<img src='img/없음.png' alt=x><p>x</p>"}, "index.html", [], "partial", "없는 파일 img/없음.png", ""),
    "external script": ({"index.html": "<script src='https://cdn.example.com/a.js'></script><button onclick='lib()'>실행</button>"},
                        "index.html", [], "partial", "cdn.example.com", ""),
    "more steps": ({"index.html": "<select id=s onchange='o.textContent=this.value'><option>a<option>b</select><p id=o></p><input id=i onkeydown=\"if(event.key==='Enter')o.hidden=true\" autofocus><div style='height:3000px'></div><footer>끝</footer>"},
                   "index.html", [{"select": "#s", "value": "b"}, {"visible": "#o"}, {"click": "#i"}, {"press": "Enter"}, {"hidden": "#o"}, {"scroll": "footer"}], "passed", "", ""),
}


def check(name):
    files, entry, steps, status, text, note = CASES[name]
    with tempfile.TemporaryDirectory() as folder:
        result = run(files, entry, steps, Path(folder))
    found = " / ".join(result["errors"] + result["warnings"])
    good = result["status"] == status and text in found and note in result["note"] and len(result["images"]) == 6
    return name, good, result


if __name__ == "__main__":
    with ProcessPoolExecutor(4) as pool:
        rows = list(pool.map(check, CASES))
    for name, good, result in rows:
        print("PASS" if good else "FAIL", name, "" if good else result)
    sys.exit(not all(good for _, good, _ in rows))
