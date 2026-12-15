# LidRelay 7.7–8.3

## 9.0 · Integrated release

- In the editor, compare a text or HTML copy, select changes and choose **Apply selected** to keep working. HTML preview renders the selected draft in memory. Use the phone toggle for a 390 pt viewport. Run scripts explicitly. Network requests remain blocked.
- Type `/research` and a question with public URLs. Include the sources you want checked. The agent uses its existing tools and approvals. Open **Web sources** below the answer to revisit or copy the list for project memory. Up to 16 distinct successful HTTPS web GETs without queries, credentials or fragments get IDs. The quote icon means the answer mentioned that ID. It cannot establish factual support or full-page reading. This command adds no separate search index. For a skill named research, use the provider prefix shown in the slash menu.
- In Deep mode, ask `/team` to compare two implementations of a small source change. When two eligible assistants supply different edits, the lead can compare the first two bounded alternatives. Conflicts are excluded from automatic application. There are no additional workers in Solo. **Undo last apply** lets you restore selected files, subject to content checks. Newly created files selected for undo will be deleted.
- A planner can choose a second image reader when collaboration is enabled. No extra reviewer is guaranteed. Specialist calls consume additional usage.

## 9.0 · 통합 릴리스

- 텍스트나 HTML을 편집하고 비교 화면에서 변경 구간을 고른 다음 **선택 적용**으로 편집을 이어갑니다. HTML 수정본은 원본을 저장하지 않고 미리 볼 수 있습니다. 휴대폰 버튼으로 390 pt 너비를 확인하세요. 스크립트는 직접 켜야 하며 네트워크 연결은 차단됩니다.
- `/research` 뒤에 질문과 확인할 공개 주소를 적으세요. 기존 웹 조회 도구와 승인 설정을 사용합니다. 답변 아래 **웹 조회 기록**에서 출처를 다시 열거나 목록을 복사해 프로젝트 기억에 붙여 넣을 수 있습니다. 쿼리·인증정보·프래그먼트가 없는 HTTPS 웹 조회에 성공하면 중복을 제외해 최대 16개까지 번호를 붙입니다. 인용 아이콘은 해당 번호가 답변에 나온다는 뜻입니다. 사실 여부와 전체 정독까지 보장하지는 않습니다. 별도 검색 색인은 없습니다. 이름이 research인 스킬은 메뉴에 표시된 제공자 접두사를 붙여 선택하세요.
- Deep에서 `/team`으로 작은 코드 변경의 두 구현안을 요청하세요. 보조 AI 두 개가 같은 파일에 다른 수정을 제안하면 용량 범위 안에서 두 후보를 주 담당이 비교할 수 있습니다. 충돌은 자동 적용에서 제외합니다. **최근 적용 되돌리기**에서 파일별 복구가 가능합니다. 새 파일을 선택하면 해당 파일이 삭제됩니다. 적용 후 내용이 달라진 파일은 복구를 중단합니다.
- 협업을 켜면 계획 담당이 이미지를 교차 확인할 AI를 선택할 수 있습니다. 추가 호출은 사용량을 소모합니다. 솔로에서는 다른 AI에 배분하지 않습니다.

The Swift client follows the active conversation over one local process or SSH connection. The Rust worker forwards user-facing answer text from Claude Code, Codex and Antigravity. Tools and internal review stay in the activity view. A short reply can arrive in one chunk. Closing the view stops the live feed and leaves the job running.

| Stage | User-visible outcome | Regression cases |
|---|---|---|
| 7.7 | Control a live run, revise its direction and regenerate a response | Stale stop, interrupted command, late steer, malformed event, resume after disconnect |
| 7.8 | Open cited evidence and identify missing input | Modified extracts, unseen visuals, oversized files, references from another job |
| 7.9 | Edit and compare artifacts without overwriting originals | Selection, Unicode, cancellation, branching and restore |
| 8.0 | Delegate independent work within a shared budget | Conflicting output, unavailable specialist, single-provider fallback |
| 8.1 | Inspect actual browser checks | Narrow and wide screens, color scheme, overlap, failed steps |
| 8.2 | Open interactive artifacts in isolation | Offline behavior, invalid output, network and navigation denial |
| 8.3 | Reuse design preferences by project | Scope, clearing saved values, Korean and English labels |

Run the shared regressions and check both macOS clients. Exercise new protocols with isolated fixtures before live work. Check obsolete controls, pointer and keyboard access, long text, scroll clearance, and compatibility with older runners. Keep provider credentials, personal projects and user files outside fixtures.

## 8.3 사용 범위

- 입력창이 비어 있으면 실행 중인 작업을 중지할 수 있습니다. 재개는 안전한 체크포인트에서만 가능합니다. 이미 보낸 외부 요청은 처리 여부를 확인해야 합니다. 다시 답변받기는 새 대화 초안을 만듭니다. Claude Code, Codex, Antigravity의 직접 답변과 최종 정리 본문이 작성 중에 표시됩니다.
- 답변의 인용 메뉴에서 추출본의 줄을 확인합니다. 전체 검토 요청은 실행 여유가 있을 때 누락 후보를 한 번 더 확인합니다. 인용 수로 정독 여부를 판단할 수 없습니다.
- UTF-8 텍스트·코드·HTML은 변경 구간을 선택해 사본으로 저장합니다. PDF와 슬라이드는 기존 피드백과 버전 비교를 사용합니다.
- 보조 AI는 제한된 파일 사본에서 변경을 제안합니다. 같은 경로의 서로 다른 제안은 자동 적용 대상에서 제외합니다. 원본 저장소에 직접 쓰지 않습니다.
- 브라우저 검사는 세 가지 폭과 두 가지 화면 모드에서 동작합니다. 입력값을 채우는 시나리오는 녹화하지 않습니다. 녹화는 390px 라이트 모드 한 화면만 남깁니다.
- 인터랙티브 HTML은 오프라인에서 실행하며 스크립트 실행은 사용자가 켭니다. 프로젝트 설정의 디자인 탭에서 템플릿·색상·지침을 관리합니다.

## Runtime and verification

Use the same source revision for the app and runner. On the execution Mac run `bash setup.sh local` or `bash setup.sh remote` for the respective edition. Optional browser checks use `bash setup-tools.sh local browser` or `bash setup-tools.sh remote browser`. The client ZIP alone does not update the runner.

Run `bash check.sh` on macOS. The stop and resume integration test uses a temporary home and a simulated provider. With the browser runtime available, run `browser-runtime/bin/python -I tests/browser_recording.py` using the path to that runtime. The second fixture deliberately fails its second interaction on all six screens. An isolated WebKit test is available with `--check-artifact` on a client compiled with ENVIRONMENT_CONTRACT.
