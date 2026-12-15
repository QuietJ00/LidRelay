# LidRelay 7.7–8.3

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
