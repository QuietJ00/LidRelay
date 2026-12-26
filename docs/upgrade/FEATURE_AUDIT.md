# 기능 전수 조사

기준: 15.2.0(c2a8048)과 이어서 작업하던 미커밋 변경. 표의 상태와 문제는 **수정 전** 조사 결과이고, 각 표 아래의 처리 상태가 현재 결과입니다.

상태: 미검토 · 검토 완료 · 문제 발견 · 구현 중 · 구현 완료 · 검증 완료 · 추가 검증 필요 · 외부 조건으로 보류

"재현"은 직접 실행해 확인한 것이고 "추론"은 코드를 읽고 판단한 것입니다. "검증 완료"는 자동 테스트나 재현 절차로 확인했다는 뜻이며, 실제 유료 계정이나 원격 Mac에서 확인했다는 뜻이 아닙니다.

## 요약

| 영역 | 기능 | 발견한 문제 | 검증 완료 | 구현 완료 | 보류·미수정·추가 확인 |
|---|---:|---:|---:|---:|---:|
| 접수·첨부 | 18 | 16 | 14 | 0 | 2 |
| 에이전트·모델 배분 | 21 | 18 | 15 | 1 | 2 |
| 앱 화면 | 40 | 20 | 10 | 9 | 1 |
| 작성·검증 단계 | 24 | 21 | 19 | 1 | 1 |
| 목록·저장·설정·설치 | 26 | 17 | 15 | 1 | 1 |
| 문서·웹 검사 | 18 | 17 | 14 | 0 | 3 |
| **합계** | **147** | **109** | **87** | **12** | **10** |

영역별로 따로 조사해 같은 문제가 둘 이상의 영역에 실린 경우가 있습니다. 문제 수는 서로 다른 원인의 수보다 많습니다.

## 접수·첨부 (18개)

| 기능 | 구현 위치 | 동작 | 접근 경로 | 의존 | 상태 | 문제 | 개선 | 테스트 유무 | 우선순위 |
|---|---|---|---|---|---|---|---|---|---|
| 요청 접수 브리지 | menu-submit.py:65 | 검증 후 실행기 호출 | 작성창 전송 | receipts, ref-process | 문제 발견 | F2, F9, F12 | 명령 재작성 제거 | receipt_test, runner_submission | P0 |
| 웹 프로젝트 ZIP 변환 | menu-submit.py:18 | index.html + wasm/tflite/onnx ZIP을 LR2로 변환 | ZIP 첨부 | Rust source_bundle | 문제 발견 | F2, F3, F4 | 일반 ZIP으로 폴백 | project_bundle.py(CI와 check.sh에 없음) | P0 |
| 소스 폴더 번들(LR2) | Paste.swift:200, packet.rs:372 | 텍스트 JSON + 바이너리 | 폴더 첨부 | DraftShelf | 문제 발견 | F1, F3, F10, F14, F15 | 공통 규칙, 스트리밍 | Rust 있음, Swift 없음 | P0 |
| 번들 에셋 저장과 상속 | packet.rs:301, project.rs:683 | sha 검증 후 작업마다 복사 | 자동 | web_probe | 동작 확인 | F14 | APFS clone | 저장만 있음, 상속 없음 | P2 |
| 기존 폴더 보완(supplement) | project.rs:578 | 텍스트 전용 폴더를 한 번 보완 | 후속 턴 폴더 첨부 | continue_project | 문제 발견 | F3, F10 | Swift 사전 차단, 안내문 | 단위 테스트만 | P1 |
| 후속 턴 | project.rs:619 | 이전 상태 승계, 참고 자료 병합 | 이어서 요청 | refs, assets | 동작 확인 | 매번 전체 복사(F14) | clone | 있음 | P2 |
| 분기(fork) | project.rs:318, packet.rs:463 | 과거 턴에서 새 대화 | 여기서 분기 | Context | 동작 확인 | 웹 ZIP 첨부 거부(F3) | 폴백 | 부분 | P1 |
| 요청 복제 | Library.swift:777 | 텍스트만 복제, 첨부 재선택 안내 | 메뉴 | Draft | 검토 완료 | 없음 | - | 범위 밖, 미확인 | P3 |
| 접수 영수증(중복 방지) | receipts.py:43, project.rs:386 | requestID별 잠금과 digest | 자동 | flock | 문제 발견 | F8 | pending 복구 | receipt_test.py(정상 경로) | P1 |
| 참고 자료 추출 | ref-process.py:227 | PDF, Office, HWP, ZIP, 이미지, 텍스트 | 파일 첨부 | pdfium 등 | 문제 발견 | F5, F6, F7, F9, F11, F13 | 파일 단위 격리 | intake.py, attachment_notes.py | P1 |
| PPTX 원본 편집 | ref-process.py:690, packet.rs:213 | PPTX 1개면 텍스트 구간 추출 | PPTX 첨부 | ppt-edit.py | 문제 발견 | F6 | 일반 참고 자료로 폴백 | Rust만 | P1 |
| 대용량 텍스트 색인 | ref-process.py:199 | 4 MiB 초과를 스트리밍 저장 | 자동 | spool | 문제 발견 | F7 | cp949 지원 | 없음 | P1 |
| 참고 자료 병합 | packet.rs:494 | R/V 번호 재부여, 이미지 예산 | 후속 턴 | manifest | 검토 완료 | 없음 | - | 있음 | P2 |
| 프로젝트 자료실 | studio_library.py:55 | 낙관적 버전, 자동 첨부 | 프로젝트 화면 | projects.lock | 문제 발견 | F4b | 저장 시 같은 검사 | project_design.py(이 불일치는 없음) | P1 |
| 형식 라우팅 | route.rs | 요청 문구로 형식 추론 | 자동 | - | 검토 완료(앞부분만 정독) | 없음 | - | 있음 | P2 |
| 작업 상태 생성, 저장 | state.rs:115, 364 | 원자적 저장, 실패 시 폴더 제거 | 자동 | projects.lock | 검토 완료 | 없음 | - | 있음 | P2 |
| 실행기 진입점 | main.rs:188 | 하위 명령 분배 | CLI, 앱 | - | 검토 완료 | 없음 | - | 통합 테스트 | P3 |
| MCP, 브라우저 호출 | extension_tools.py:23, 92 | 승인된 1회 호출 | 에이전트 | mcp-servers.json | 검토 완료(실행 안 함) | F16 | 오류 본문 전달 | Python 쪽 없음 | P3 |

### 발견 사항과 처리 상태

| 번호 | 내용 | 처리 |
|---|---|---|
| F1 | P0] 접수는 허용하지만 발행이 거부하는 파일: 모델 작업을 모두 마친 뒤 실패 — REPRODUCED | 검증 완료 |
| F2 | P0] 웹 ZIP보다 먼저 첨부한 파일이 조용히 사라짐 — REPRODUCED | 검증 완료 |
| F3 | P1] 웹 ZIP 자동 변환이 이전에 접수되던 ZIP을 거부 — REPRODUCED | 검증 완료 |
| F4 | P1] 보호 규칙의 과잉 차단: 흔한 파일 하나가 제출 전체를 막음 — REPRODUCED | 검증 완료 |
| F5 | P1] 4천만 화소 초과 사진 한 장이 제출 전체를 실패시킴 — REPRODUCED | 검증 완료 |
| F6 | P1] 이미지로만 된 PPTX 한 개는 첨부 불가 — REPRODUCED | 검증 완료 |
| F7 | P1] 4 MiB 초과 cp949 텍스트/CSV 실패 — REPRODUCED | 검증 완료 |
| F8 | P1] 접수 도중 브리지가 죽으면 요청이 영구 `pending` — REPRODUCED | 검증 완료 |
| F9 | P2] 비밀값 정규식이 일반 단어에 반응 — REPRODUCED | 검증 완료 |
| F10 | P2] 후속 턴 폴더 첨부가 전송 후에야 거부됨 — REPRODUCED(같은 Rust 경로를 ZIP으로 확인, 앱 UI는 미실행) | 추가 검증 필요 · 접수 전 사유는 표시, 앱에서 미리 막지는 않음 |
| F11 | P2] 한국어 Windows ZIP의 파일명이 깨짐 — REPRODUCED | 검증 완료 |
| F12 | P2] `-`로 시작하는 요청 거부 — REPRODUCED | 검증 완료 |
| F13 | P2] ZIP 항목 하나가 전체를 실패시킴 — REPRODUCED | 검증 완료 |
| F14 | P2] 대형 번들의 메모리와 디스크 사용 — REPRODUCED | 추가 검증 필요 · 앱 쪽 전송은 스트리밍으로 변경, 실행기는 최대 512MB를 메모리로 읽음 |
| F15 | P3] `(로컬 경로)`, `(로컬 경로)` 아래 폴더의 상대 경로 오류 — REPRODUCED | 검증 완료 |
| F16 | P3] MCP 도구 오류 내용 유실 — INFERRED | 검증 완료 |

## 에이전트·모델 배분 (21개)

| 기능 | 구현 위치 | 동작 | 접근 경로 | 의존 | 상태 | 문제 | 개선 | 테스트 | 우선순위 |
|---|---|---|---|---|---|---|---|---|---|
| Solo 고정 | runtime.rs:25, settings/models.rs:103 | provider·model·effort가 다르면 호출 거부 | 작성창 Solo | provider | 정상 | 고정 위반 없음(E2E 확인). 오류가 한도로 오분류되면 바로 멈춤(F1) | F1 | 있음 | P1 |
| Auto 난이도 분류 | routing/scope.rs:27 | 키워드·길이로 Direct/Review/Plan/Split | 팀 모드 auto | models::task | 문제 | 부분 문자열 오분류(F11) | 단어 경계·예외 | 있음(인사말 등 누락) | P1 |
| 제공자 순위 | routing.rs:120 | 작업 종류·이력·잔여량 점수 | 모든 Auto 호출 | cache | 문제 | 후속 질문에서 이전 대화로 분류(F10), 한도 실패를 품질로 집계(F14) | F10, F14 | 있음 | P1 |
| Eco / 적응형 승격 | routing/models.rs:224, agent.rs:182 | 가벼운 모델 우선, 1회 승격 | 프로필 | mission | 정상 | 추가 분석 0개. 단계 8은 연장으로 최대 16까지 늘 수 있음(설계) | 문서에 연장 상한 표기 | 있음 | P3 |
| Team 협업 | routing/team.rs:317 | 계획 1회 + 전문가 1~2명, 재시도 1회 | /team, auto | workspace, meter | 일부 문제 | 중단 후 상태 잔존(F21). 한글 파일명 제외(F17)는 해결됨 | F21 | 있음 | P2 |
| 토론(debate) | agent/mission.rs:30, context.rs:22 | 제안 후 상호 비평 | Mission | charge | 문제 | 한 곳 한도 소진 시 전체 중지(F8) | F8 | 거의 없음 | P1 |
| Provider 호출 | provider.rs:257 | 별도 프로세스 그룹, 제한 시간, 중지 확인 | 내부 | stream, vision | 문제 | F1, F5, F6, F7, F13 | 각 항목 | 있음(Codex 정지 위주) | P1 |
| 스트림 해석·미리보기 | stream.rs:176, stream/work.rs | 3개 CLI 이벤트 해석, 답변만 표시 | LiveAnswer | regex | 일부 문제 | 완료 메시지 없는 Codex 턴(F7), 미리보기 비밀 오탐은 해결됨 | F7 | 있음 | P1 |
| 한도 감지·자동 대기 | runtime.rs:110, settings/quota.rs:616 | 초기화 시각까지 대기, 최대 6회 | autoResume | usage 조회 | 문제 | F8, F9, F16 | 각 항목 | 있음 | P1 |
| 중지 | main.rs:46, guard/process.rs:285 | stop 표식 확인 후 그룹 종료 | 중지 버튼 | attempt_id | 대체로 정상 | GET 조회 중 중지하면 재개 불가(F12) | F12 | 있음 | P2 |
| 재시작 복구 | runtime.rs:429 | run.lock + worker_pid로 중단 판단 | 재개 버튼 | checkpoint | 문제 | PID 재사용 시 재개 불가(F4), CLI 고아(F5) | F4, F5 | 있음(죽은 PID만) | P1 |
| 외부 작업 중복 방지 | guard.rs:596, agent.rs:140 | inflight/active_command 저널, 같은 변경 거부 | 내부 | checkpoint | 정상 | 변경 요청 재실행 경로를 찾지 못함 | - | 있음 | - |
| 권한 가드·승인 | guard.rs:249, 222 | nonce·digest 결합 승인, manual/auto/turbo | 승인 카드 | catalog | 정상 | 자체 정책 우회를 찾지 못함. 비밀 오탐(F2) | F2 | 있음 | P1 |
| 셸 샌드박스 | guard/shell.rs:11 | 기본 거부, 네트워크 없음, 작업 폴더만 쓰기 | shell 도구 | sandbox-exec | 정상(코드 검토) | 비밀 오탐으로 정상 명령 거부(F2) | F2 | 일부 | P1 |
| 웹·GitHub 조회 | agent_http.py | 공인 IP 고정 GET, gh api | web/github 도구 | doc-runtime | 문제 | 리다이렉트, EUC-KR, PDF(F18) | F18 | 확인 못 함 | P2 |
| 이미지 입력 | vision.rs, agent/attachments.rs | Claude 인라인, agy 임시 폴더 | 첨부 | provider | 정상(코드 검토) | 발견 없음 | - | 있음 | - |
| 후속 요청 맥락 | intake/project.rs:621 | 이전 task + 요약으로 새 작업 | 이어서 질문 | catalog | 문제 | F3 | F3 | 있음(긴 답변 없음) | P1 |
| 토큰 측정·예산 | meter.rs | CLI가 보고한 사용량만 합산 | Mission 예산 | stream | 정상 | 중단된 호출은 집계되지 않음 | 추정치 별도 표시 | 있음 | P3 |
| /research 근거 | research.rs | 성공한 GET만 @W로 인용 | /research | web | 정상 | F18의 영향으로 근거가 빈약해짐 | F18 | 있음 | P2 |
| 패키지 설치 승인 | guard/install.rs | bottle 체크섬·증명 확인 후 설치 | 설치 승인 | brew, gh | 정상(코드 검토) | 실제 brew로는 확인하지 않음 | - | 있음 | - |
| 변경 알림 | events.rs | Darwin 알림으로 화면 갱신 | 앱 연결 | notify | 정상(코드 검토) | 발견 없음 | - | 확인 못 함 | - |

### 발견 사항과 처리 상태

| 번호 | 내용 | 처리 |
|---|---|---|
| F1 | 무관한 오류를 "사용량 한도"나 "로그인 필요"로 오분류 — provider.rs:103-136 — REPRODUCED | 검증 완료 |
| F2 | 비밀키 정규식이 일반 단어를 키로 오인 — guard/policy.rs:7, studio_library.py:13, Paste.swift:247 — 일부 해결, 남은 부분 REPRODUCED(policy.rs) | 검증 완료 |
| F3 | 후속 질문에서 이전 답변이 잘리고, 특정 길이에서는 접수 실패 — intake/project.rs:609-623, 754-756 — REPRODUCED | 검증 완료 |
| F4 | PID가 재사용되면 중단된 작업을 재개할 수 없음 — runtime.rs:418-427, 457-468, dashboard/state.rs:27-42 — REPRODUCED | 검증 완료 |
| F5 | 실행기가 강제 종료되거나 CLI가 먼저 끝나면 하위 프로세스가 남음 — provider.rs:31-47, 287-292 — REPRODUCED (중복 과금은 INFERRED) | 검증 완료 |
| F6 | 완성된 답변을 버리고 시간 초과 처리 — provider.rs:410-421 — REPRODUCED | 검증 완료 |
| F7 | 최종 메시지 없이 끝난 Codex 턴에서 제한 시간까지 대기 — stream.rs:307-313, provider.rs:442 — REPRODUCED | 검증 완료 |
| F8 | 한 제공자의 한도 소진이 작업 전체를 멈춤 — runtime.rs:382-385, agent/mission.rs:96-107 — REPRODUCED | 검증 완료 |
| F9 | `--auto-resume`이 회복된 한도를 풀지 못함 — runtime.rs:488, settings/quota.rs:637-655 — REPRODUCED | 검증 완료 |
| F10 | 후속 요청의 제공자 선택이 이전 대화 내용에 좌우됨 — routing.rs:167-202 — REPRODUCED | 검증 완료 |
| F11 | 난이도 분류의 부분 문자열 오탐 — routing/scope.rs:123-207, 32-43 — REPRODUCED | 검증 완료 |
| F12 | 읽기 전용 조회 중 중지하면 작업이 영구 종료 — guard.rs:404-409, 732 — REPRODUCED(상태 전이 단위) | 검증 완료 |
| F13 | 주 경로에 무응답 감지가 없음 — runtime.rs:326 — INFERRED | 외부 조건으로 보류 · 실제 모델의 응답 지연 자료가 있어야 기준을 정할 수 있음 |
| F14 | 한도·로그인 실패를 모델 품질로 집계 — routing/cache.rs:91-117, runtime.rs:375 — REPRODUCED | 검증 완료 |
| F15 | 전부 실패해도 같은 제공자들을 한 번 더 호출 — agent.rs:909 → agent/quality.rs:487 — REPRODUCED | 구현 완료 · 전용 회귀 테스트 없음 |
| F16 | Mac이 잠들면 한도 대기 시간이 늘어남 — runtime.rs:117-123 — INFERRED | 추가 검증 필요 · 벽시계 기준으로 변경, 실제 잠자기는 미실행 |
| F17 | [해결됨] 한글 이름 파일이 팀 분석에서 빠짐 — routing/workspace.rs — 첫 스냅샷에서 REPRODUCED, 현재 코드에서 세 파일 모두 포함됨 | 검증 완료 · 이번 작업 전에 이미 해결됨 |
| F18 | 웹 조회가 흔한 페이지에서 실패하거나 깨짐 — agent_http.py:30-32, 67 — REPRODUCED(모의 응답) | 검증 완료 |

## 앱 화면 (40개)

| 기능 | 구현 위치 | 동작 | 접근 경로 | 의존 | 상태 | 문제 | 개선 | 테스트 | 우선순위 |
|---|---|---|---|---|---|---|---|---|---|
| 메뉴 막대 상태·우클릭 메뉴 | main.swift:5, 213-236 | 작업/사용량 표시, 60초 갱신 | 메뉴 막대 | Store | 부분 | 영어 UI에 한국어 문구(F6) | `tr()` | 없음 | P2 |
| 팝오버 패널 | Panel.swift:81 | 작업·사용량·오프라인/인증/재시도 | 메뉴 막대 클릭 | Store, Endpoint | 정상 | 일부 문구 미번역 | 번역 | 화면 | P2 |
| 사용량 표시 | Usage.swift:105, 195 | 5시간/주간 잔량, 초기화 시각 | 패널, ⌘U | Store | 정상 | 과거 추이 없음 | 이력 | 화면 | P2 |
| 알림 | Activity.swift:138 | 완료·확인 필요·잔량·재연결 | 설정 | UNUserNotification | 부분 | 문구 일부 미번역(181, 192, 203) | `tr()` | 없음 | P2 |
| 작업 공간·사이드바 | Library.swift:701 | 프로젝트, 고정, 이름, 이동, 보관, 접기 | 창 | Studio | 부분 | 전송 중 전체 잠김(F4) | 대화별 상태 | 계약 일부 | P1 |
| 휴지통 | Library.swift:133, Drafts.swift:325 | 이동/복원/비우기, 초안 보호 | 사이드바 | Studio | 정상 | 없음 | - | 계약, 화면 | - |
| 빈 프로젝트 삭제 | Library.swift:835-837 | 확인 없이 삭제 | 폴더 메뉴 | projects.rs:677 | 결함 | 초안 고립(F7) | 초안 확인 | 없음 | P0 |
| 통합 검색 | Library.swift:134, 1443 | 제목·결과물·내용 | ⌘F | 브리지 | 정상 | - | 빠른 전환 | 없음 | P2 |
| 작성창·초안 | Compose.swift:120, Drafts.swift:59 | 대화별 초안, 0.25초 자동 저장 | 창 | DraftShelf | 부분 | F3, F4, F10 | 아래 | 계약 | P1 |
| 전송·재시도 | Drafts.swift:184-290, Dashboard.swift:28-101 | 요청 ID 저장 후 전송, 영수증 확인 뒤 재전송 | ⌘↩ | ssh/로컬 실행기 | 결함 | SIGPIPE 충돌(F1) | NOSIGPIPE | 계약 일부 | P0 |
| 파일 첨부 | Compose.swift:4, Paste.swift:6 | 선택/끌기/붙여넣기, 최대 64개 | ⌘O | Submission | 부분 | 오류가 숨음(F3) | 표시 조건 | 계약 | P1 |
| 소스 폴더 첨부 | Compose.swift:185-219, Paste.swift:200 | 폴더를 한 payload로 묶음 | 첨부/끌기 | SourceFolder | 결함 | F2, F5, F9 | 스트리밍·사유 | 없음(Swift) | P1 |
| 화면 캡처·받아쓰기 | Compose.swift | 캡처 첨부, 음성 입력 | 첨부 메뉴 | macOS 권한 | 부분 | 전송 후 오류 숨음(F3) | 동일 | 없음 | P2 |
| 슬래시 명령·스킬 | SlashToken.swift:3, SkillPreferences.swift:165 | 입력 중 명령 후보 | `/` | 카탈로그 | 정상 | - | 사용자 템플릿 | composer-commands | P2 |
| 대기열·바로 반영 | Activity.swift:72, Compose.swift:275 | 다음 단계 적용/완료 후 | 진행 중 작성창 | enqueue | 부분 | F10, 미번역 | 사유 표시 | 없음 | P2 |
| 권한 수동/자동/터보 | Permissions.swift:31, 153 | 요청별 허용/거절 | 작성창, 카드 | 브리지 | 부분 | 카드 제목 미번역(F6) | `tr()` | 없음 | P2 |
| 오케스트레이터/단독 모델 | Solo.swift:171, 242 | 프로필 또는 모델 선택 | 작성창 | SoloCatalog | 정상 | - | - | 계약 | - |
| 실행 계획 검토 | PlanPreview.swift:44 | 계획 편집, 목표/토론/한도 | ⇧⌘↩ | plan | 결함 | 터보 취소 시 유실(F8) | Bool 반환 | 없음 | P1 |
| 실시간 답변 | LiveAnswer.swift:5 | 진행 답변 스트림 | 대화 | ssh | 부분 | 오프라인 5초마다 재접속 | 백오프 | session-client 일부 | P2 |
| 실시간 작업 공간 | Workspace.swift:21, 102 | 페이지·증거 표시 | 대화, 미리보기 탭 | WorkFeed | 정상 | - | - | 화면 | - |
| 답변 렌더링 | RichAnswer.swift:4, 48 | 마크다운/표/코드 WebView | 대화 | WebKit | 부분 | WebKit 종료 후 원문만 표시(116) | 1회 재로드 | 없음 | P2 |
| 분기·복제·재생성 | Library.swift, ReviewActions.swift:3 | 후속 작업 | 메뉴 | fork | 정상 | - | - | 없음 | - |
| 곁가지 질문 | Library.swift:1538 | 별도 질문·답 | 대화 | QuickQuestion | 부분 | Esc로 내용 소실 | 대화별 보존 | 없음 | P2 |
| 출처 | Library.swift:10, SourcePages.swift:28 | 출처 목록·원문 | 답변 | 브리지 | 정상 | 번역 누락 1(40) | en 추가 | 없음 | P3 |
| 미리보기 | Preview.swift:6, 258, 565 | 웹/PDF/QuickLook/코드/HTML/이미지 | ⌥⌘P | WebKit | 부분 | 취소해도 다운로드 지속(340-352) | 취소 전파 | 계약(HTML) | P2 |
| 피드백·영역 선택 | Feedback.swift:6, 102, 152 | 요소/영역을 요청에 첨부 | 미리보기 | WebKit | 정상 | 번역 누락 3 | en 추가 | 없음 | P3 |
| 버전 비교·편집 | Revisions.swift:44, 176, 397 | 비교, 이어서 작업, 편집 | 미리보기 | CompareCache | 부분 | 사본 저장 대치 실패(F11) | 원자적 쓰기 | 없음 | P1 |
| 로컬 폴더 적용·되돌리기 | Changes.swift:53, 235, 316 | 부분 적용, 복원 | 결과 메뉴 | 파일 시스템 | 정상 | 되돌리기 백업이 쌓임(71-73, 153) | 보존 기한 | 계약 | P3 |
| 결과 다운로드 | Downloads.swift:5, 72, 116 | 스트림·해시 확인 | 결과 카드 | download | 정상 | - | - | 계약 | - |
| 플랫폼 검사 | PlatformReport.swift:17, 59, 147 | 화면 갤러리·녹화 | 결과 | 브리지 | 부분 | 녹화 저장 대치 실패(F11) | 동일 | 없음 | P2 |
| 작업 상세 | Detail.swift:10, DetailBody.swift:3 | 단계·모델·검증·경로 | 상태 클릭 | detail | 부분 | 영어 UI가 한국어(F6) | `tr()` | 없음 | P1 |
| 프로젝트 지침·자료·기억 | ProjectSpace.swift:52 | 지침, 공용 자료, 디자인 | 폴더 메뉴 | 브리지 | 부분 | Esc로 편집 소실 | 변경 확인 | 없음(Swift) | P2 |
| 스킬/MCP/브라우저 정책 | SkillPreferences.swift:309 | 켜기/끄기 | 설정 | 브리지 | 부분 | 메시지 미번역, 편집 소실 | 동일 | 없음 | P2 |
| 모델 파이프라인 | ModelPreferences.swift:59 | 단계별 모델 | 설정 | 브리지 | 부분 | 창 재호출 시 편집 소실 | 변경 확인 | 없음 | P2 |
| 개발 도구·CLI 관리 | AppPreferences.swift:71 | 설치·업데이트 | 설정 | toolchain | 정상 | - | - | 계약 | - |
| 외형·언어·로그인 항목 | AppPreferences.swift:30-70 | 설정 | 설정 | UserDefaults | 정상 | - | - | 화면 | - |
| 앱 자동 업데이트 | AppUpdater.swift:18 | 서명 확인 후 교체 | 설정 | GitHub | 부분 | 실행 시에만 확인(F13) | 주기 확인 | 없음 | P2 |
| SSH 연결·인증 | Endpoint.swift:3 | 호스트, 키체인 | 패널 | ssh | 정상 | - | - | 계약, 화면(remote) | - |
| 비공개 저장소 만들기 | GitHubRepo.swift:3 | gh로 저장소 생성 | (도달 불가) | gh | 미작동 | 죽은 코드(F12) | 연결 또는 제거 | 이름 파싱만 | P2 |
| 표준 메뉴·단축키 | main.swift:31-41 | 편집 메뉴 5개 | 메뉴/키 | AppKit | 결함 | 다시 실행·닫기 등 없음(F9b) | 메뉴 추가 | 없음 | P1 |

### 발견 사항과 처리 상태

| 번호 | 내용 | 처리 |
|---|---|---|
| F1 | 첨부 업로드 중 연결이 끊기면 앱이 강제 종료된다 — 재현 | 검증 완료 |
| F7 | 빈 프로젝트를 삭제하면 작성 중이던 초안을 열 수 없게 된다 — 재현(상태 로직) | 검증 완료 |
| F2 | 소스 폴더 첨부가 메모리를 약 2배 쓰고 메인 스레드에서 파일을 쓴다 — 메모리 재현, 멈춤은 추론 | 검증 완료 |
| F3 | 한 번 보낸 뒤에는 첨부 오류와 안내가 보이지 않는다 — 추론 | 구현 완료 · 빌드와 코드 확인만 했고 화면 조작은 미실행 |
| F4 | 업로드하는 동안 작업 공간 전체가 잠기고 취소할 수 없다 — 추론 | 구현 완료 · 빌드와 코드 확인만 했고 화면 조작은 미실행 (중단된 업로드는 테스트함) |
| F5 | 소스 폴더 실패 사유를 알 수 없다 — 재현 | 검증 완료 |
| F6 | 영어 UI에 한국어가 그대로 나온다 — 재현 | 검증 완료 |
| F8 | 터보 확인을 취소하면 편집한 실행 계획이 사라진다 — 추론 | 구현 완료 · 빌드와 코드 확인만 했고 화면 조작은 미실행 |
| F9 | 소스 폴더가 정상 코드를 이름만으로 제외한다 — 재현 | 검증 완료 |
| F9b | 다시 실행(⇧⌘Z)과 표준 창 단축키가 없다 — 재현(메뉴 구성) | 검증 완료 |
| F11 | 저장 패널에서 "대치"를 골라도 저장이 실패한다 — 재현(쓰기 동작) | 검증 완료 |
| F10 | 참조 버전이 있으면 진행 중 대화에서 전송 버튼이 이유 없이 비활성이다 — 재현(화면) | 구현 완료 · 빌드와 코드 확인만 했고 화면 조작은 미실행 |
| F12 | 비공개 저장소 만들기는 실행되지 않는다 — 추론(호출 경로 전수 확인) | 검토 완료 · 승인을 받는 에이전트 경로가 있어 연결하지 않음 |
| F13 | 자동 업데이트를 앱 시작 때만 확인한다 — 추론 | 구현 완료 · 빌드와 코드 확인만 했고 화면 조작은 미실행 |
| F14 | 첨부 지문에 장치 번호가 들어 있다 — 형식은 재현, 영향은 추론 | 검증 완료 |
| F15 | 손상된 초안 파일을 조용히 건너뛴다 — 재현 | 검증 완료 |
| F16 | Esc나 창 전환으로 입력이 사라진다 — 추론 | 구현 완료 · 계획과 프로젝트 지침만 적용, 화면 클릭 미실행 |
| F17 | 깨어난 뒤 복구가 늦을 수 있다 — 추론 | 구현 완료 · 실제 네트워크 단절은 미실행 |
| F18 | WebKit 프로세스가 종료되면 답변이 원문으로 남는다 — 추론 | 구현 완료 · WebKit 강제 종료는 미실행 |
| F19 | 아이콘 버튼에 접근성 이름이 없다 — 추론 | 구현 완료 · VoiceOver 실제 낭독은 미실행 |

## 작성·검증 단계 (24개)

| 기능 | 구현 위치 | 동작 | 접근 경로 | 의존 | 상태 | 문제 | 개선 | 테스트 | 우선순위 |
|---|---|---|---|---|---|---|---|---|---|
| 단계 실행·재개 | pipeline.rs:63-158 | next 0→3, 단계별 체크포인트 | run/submit/resume, 앱 재시도 | runtime, cycle | 문제 발견 | F3, F4 | 재질문, 통과본 제공 | 일부(통합) | P0 |
| 계획·구현 | pipeline/phase.rs:295-505 | 모델 응답을 후보 파일에 병합 | 단계 0, 1 | workspace, document | 문제 발견 | F3 | 오류를 알려 1회 재질문 | 일부 | P0 |
| 독립 검토 | phase.rs:228-379 | 작성자 제외, 읽기 전용 | 단계 2 | routing | 문제 발견 | F4, F14 | 검토 실패 시 미완료 처리 | 있음 | P1 |
| 시각 검토 | pipeline/platform.rs:615-695 | 표본 이미지 검토, 관찰 재사용 | 단계 2 직전 | vision | 동작 | 재개 시 다시 호출(F16) | 스냅샷이 같으면 재사용 | 일부 | P2 |
| 최종 판단 | phase.rs:383-395, 496-503 | approve/action 처리 | 단계 3 | cycle | 문제 발견 | F4 | 통과본 제공 | 간접 | P0 |
| 수정 반복 | pipeline/cycle.rs:145-276 | 2/3/5회, 반복 감지, 예비 1회 | 자동 | verify | 문제 발견 | F6, F12 | 아래 | 있음 | P1 |
| 목표 충족 판정 | cycle.rs:23-73 | 원문 근거 대조 | 목표 모드 | platform_checks | 문제 발견 | F6 | 수정 가능하면 revise 유지 | 없음 | P1 |
| 최선본 보존·선택 | cycle.rs:278-411, production.rs:255-313 | 통과본과 최신본 비교 | 자동 | production | 문제 발견 | F13 | 검증 정보도 함께 선택 | 있음 | P1 |
| Python 단위 테스트 | pipeline/verify.rs:220-316 | 샌드박스 unittest | 소스 폴더·pilot | doc-runtime | 문제 발견 | F7, F8 | 아래 | 없음 | P0 |
| 구문 검사 | verify.rs:139-212 | py/swift/js, 최대 60개 | 자동 | Node, CLT | 문제 발견 | F9 | JSX는 검사 제외 | 없음 | P1 |
| npm test/build | pipeline/web.rs:207-331 | 오프라인 샌드박스 실행 | web_root, check-web | Node 런타임 | 문제 발견 | F8 | 상대 경로 모듈 누락은 실패 | 없음 | P1 |
| 플랫폼 감지·검사 | platform.rs:4-105, 334-470 | 플랫폼 판별 후 브라우저 또는 외부 worker | 자동 | web_probe, check-worker | 동작 | 진입점 F15 | 진입점 규칙 통일 | 감지만 | P2 |
| 브라우저 검사 | web_probe.py | 3화면×2테마, 단계 실행, 녹화 | browser 권한 | playwright | 문제 발견 | F5, F10, F11 | 아래 | 있음 | P0 |
| 화면 배치 검사 | platform.rs:472-613 | HTML/PDF/Office 표본 | 문서, 브라우저 미사용 | LayoutProbe.swift | 문제 발견 | F15 | 아래 | 일부 | P2 |
| 문서 생성·부분 수정 | pipeline/document.rs:83-188, 336-406 | JSON→파일, 항목별 repair | 문서 작업 | doc-render.py | 문제 발견 | F3, F9b | 아래 | 있음 | P0 |
| 대형 저장소 조회·편집 | pipeline/workspace.rs:208-609 | list/read/find, edits | 색인 저장소, 큰 소스 | git | 문제 발견 | F3, 회차마다 전체 프롬프트 재전송 | 재질문 | 일부 | P1 |
| 바이너리 자산 | platform.rs:168, web_probe.py:54-68 | 해시 확인 후 브라우저에 제공 | 소스 폴더·웹 ZIP | intake | 부분 동작 | F17 | 아래 | 있음 | P1 |
| 결과 게시 | output/publish.rs:19-193 | 준비 폴더→독점 rename | 전 작업 | dashboard | 문제 발견 | F1, F2, F13 | 규칙 단일화 | 있음 | P0 |
| 게시 복구 | publish.rs:197-278, output.rs:553-573 | 커밋 의도와 해시 대조 | resume | fs | 동작 | F1이면 영구 실패 | 게시 전 경로 확인 | 있음 | P1 |
| 에이전트 결과 확인·검토 | output.rs:313-493, output/review.rs | 파일 열기, 검토, 보관 | finish/answer | inspect | 문제 발견 | F18b | 빈 `__init__.py` 허용 | 있음 | P2 |
| 요구 파일 추론 | output/deliverables.rs:55-178 | 형식·개수·이름 추출 | 모든 요청 | 정규식 | 문제 발견 | F9c | 아래 | 일부 | P1 |
| 출력 형식 제약 | output/constraints.rs | JSON만, 코드 블록, 영어 단어 수 | 직접 답변 | - | 동작(범위 좁음) | 한국어 분량 제한과 "in at most N words" 미적용 | 확장 | 있음 | P2 |
| 계획 미리보기·질문·편집 | plan.rs:22-124 | 제공자 순차 시도 | 메뉴 | provider | 문제 발견 | F18a | 다음 제공자로 진행 | 없음 | P2 |
| 품질 지침·초안 점검 | production.rs:43-251 | 단계별 지침, 문서 점검 | 전 단계 | routing | 동작 | - | - | 있음 | P3 |

### 발견 사항과 처리 상태

| 번호 | 내용 | 처리 |
|---|---|---|
| F1 | 접수된 경로가 게시에서 거부되어 결과 전체를 잃음 — 재현 | 검증 완료 |
| F2 | 일반 CSS 클래스가 비밀키로 오인되어 작업 실패 — 재현 | 검증 완료 |
| F3 | 모델의 형식 실수 한 번으로 작업 전체가 실패 — 재현(금지 경로), 나머지 추론 | 검증 완료 |
| F4 | 검사를 통과한 후보가 검토·최종 판단의 응답 오류로 게시되지 않음 — 재현 | 검증 완료 |
| F5 | 자산 없는 웹 프로젝트의 로컬 fetch가 CSP에 막혀 정상 코드가 실패 — 재현 | 검증 완료 |
| F8 | 실제 테스트 실패가 "환경 문제"로 숨겨짐 — 재현(Python), 추론(npm) | 검증 완료 |
| F9b | 슬라이드 번호를 전체 장수로 오해 — 재현(함수) | 검증 완료 |
| F6 | 목표 모드에서 수정 반복이 첫 회에 중단 — 재현(함수) | 검증 완료 |
| F7 | Python 테스트의 거짓 실패 — 재현 | 검증 완료 |
| F9 | JSX가 든 `.js`를 구문 오류로 판정 — 재현(동일 명령) | 검증 완료 |
| F9c | 결과 파일 요구 추론 오류 — 재현 | 검증 완료 |
| F10 | 누락 리소스가 하나 있으면 실제 JS 오류가 경고로 낮아짐 — 재현 | 검증 완료 |
| F11 | 브라우저 검사 제한 시간이 짧아 유효한 검사가 "환경 오류"가 됨 — 일부 재현 | 검증 완료 |
| F12 | 반복 감지가 양방향으로 틀림 — 재현(함수) | 검증 완료 |
| F13 | 보존본을 게시하면서 최신 실패본의 검증 기록을 붙임 — 재현 | 검증 완료 |
| F14 | 이미 실패한 후보에 검토와 최종 판단을 모두 호출 — 재현 | 검증 완료 |
| F17 | 바이너리 자산 전달 범위 — 추론 | 검증 완료 |
| F15 | 진입점 선택 불일치 — 재현(선택 규칙) | 검증 완료 |
| F16 | 기타 — 추론 | 추가 검증 필요 · 일부만 수정 |
| F18a | 계획 미리보기가 다음 제공자로 넘어가지 않음 — 추론 | 구현 완료 · 전용 회귀 테스트 없음 |
| F18b | 빈 `__init__.py`가 결과 전체를 막음 — 재현 | 검증 완료 |

## 목록·저장·설정·설치 (26개)

| 기능 | 구현 위치 | 동작 | 접근 경로 | 의존 | 상태 | 문제 | 개선 | 테스트 | 우선순위 |
|---|---|---|---|---|---|---|---|---|---|
| 작업 목록(메뉴 막대) | runner/src/dashboard/state.rs:285 | 전체 체크포인트를 읽어 활성/과거 분류 | 메뉴 막대, `list` | projects.json | 작동 | F2, F3, F8 | 상태 캐시, run.lock 판정 | 있음 | P1 |
| 작업 상세 | state.rs:496 | 단계·검증·파일·승인 표시 | 상세 화면 | run.json | 작동 | F13 | 파일 오류 필드 | 있음 | P2 |
| 동기화(revision/stamp) | projects.rs:294 | 변경분만 재전송 | 라이브러리 폴링 | session.rs | 결함 | F1, F4, F8 | 생존 상태를 revision에 포함 | 부분(워커 사망 없음) | P0 |
| 지속 세션·델타 | session.rs:17, 81 | stdin/stdout, 행 해시 패치 | RelaySession.swift | events.rs | 작동 | 대량 작업 시 12초 제한에 근접 | F8 | 있음 | P1 |
| 프로젝트 생성/이름/이동/삭제 | projects.rs:600 | 잠금 후 폴더 변경, 원자 저장, 롤백 | 사이드바 | projects.lock | 작동 | F5 | 백업본 | 있음 | P1 |
| 휴지통 이동/복원 | projects.rs:405 | 실행 잠금 확인 후 표시 | 사이드바 | run.lock | 부분 | F3, F12 | 대기·한도 상태 허용 | 있음 | P1 |
| 휴지통 비우기 | projects.rs:449 | staging 이동 → 저장 → 삭제 | 휴지통 | 결과 폴더 | 결함 | F6 | 저널 복구 | 정상 경로만 | P0 |
| 검색 | evidence.rs:154 | 최근 500개 부분 일치, 60건 | 사이드바 검색 | 체크포인트 | 결함 | F9 | final_answer, 정규화, 잘림 표시 | 부분 | P1 |
| 기억 제안 | evidence.rs:216 | 최근 24개에서 선호·결정 추출 | 프로젝트 공간 | 체크포인트 | 작동 | 손상 1건이면 전체 오류(INFERRED) | 건너뛰기 | 있음 | P3 |
| 자료 발췌 | evidence.rs:22 | 해시 확인 후 줄 단위 읽기 | 인용 클릭 | refs | 작동 | 확인된 문제 없음 | - | 있음 | P3 |
| 대화 타임라인 | timeline.rs:121 | 턴·이벤트·인용 구성 | 대화 화면 | stream.rs | 부분 | F10 | 손상 턴만 표시 | 있음 | P1 |
| 후속 요청 대기열 | studio.rs:77, 181 | 잠금, 중복 방지, 워커 제출 | 작성창 | receipts | 결함 | F7 | 워커 재기동 | 정상 경로만 | P1 |
| 승인/보관/재작업 | review.rs:77, 207 | 버전 확인 후 기록, 자식 작업 생성 | 상세 화면 | runtime.rs | 작동 | F3 | 시작 실패 기록 | 있음 | P1 |
| 중지/재개 | projects.rs:741 | 표시 파일, `resume` 실행 | 대화 화면 | runtime.rs | 부분 | F2 | run.lock 판정 | 있음 | P1 |
| 다운로드·미디어 | files.rs:285, 391, 523 | 허용 경로·해시 확인 | 파일 목록 | 결과 폴더 | 작동 | F13 | 오류 구분 | 있음 | P2 |
| 사용량 조회 | settings/quota.rs:334, 479 | 3개 CLI 병렬 조회 | 메뉴 막대, `quota` | tmux, CLI | 결함 | F11 | 실패 상태 전달 | 부분 | P1 |
| 자동 대기 | quota.rs:616 | 초기화까지 대기, 최대 6회 | `--auto-resume` | 체크포인트 | 작동(코드 확인) | F11의 영향 | - | 있음 | P2 |
| 모델 정책 | settings/models.rs:174, 456 | 프로필 저장, 최신 모델 대체 | 설정 | models.json | 부분 | F14 | 문서화 또는 적용 | 있음 | P2 |
| 단독 모델 | models.rs:103 | 요청에 모델 고정 | 실행 방식 선택 | CLI 카탈로그 | 작동(코드 확인) | 확인된 문제 없음 | - | 부분 | P3 |
| 스킬·도구 설정 | settings/capabilities.rs:468 | 목록, 정책 저장 | 설정 | 플러그인 폴더 | 간략 검토 | 확인된 문제 없음 | 추가 검토 | 있음 | P3 |
| 개발 도구·Homebrew | toolchain.rs:407, packages.rs:277 | 공식 bottle, 체크섬, 증명 확인 | 설정 | gh, brew | 작동(코드 확인) | 실제 설치 미검증 | - | 있음 | P2 |
| CLI 업데이트 | codex_update.rs:235, 363 | 실행 종료 대기 후 갱신 | 설정, 6시간 주기 | run.lock | 작동 | F16 | 대기 상한 | 있음 | P2 |
| 앱 업데이트 | AppUpdater.swift:46, Update.swift | 서명 확인, 종료 시 교체 | 설정 | GitHub Releases | 작동(코드 확인) | F17 | 결과 기록 | 확인 안 함 | P2 |
| Python 격리 경로 | host.rs:8 | 공유 저장소와 겹침 차단 | 내부 | venv | 작동 | 확인된 문제 없음 | - | 있음 | P3 |
| 설치 | setup.sh | 빌드, venv, 파일 교체 | 터미널 | cargo, pip | 부분 | F15 | 잠금 유지 | 없음 | P1 |
| 빌드/릴리스/CI | build.sh, release.sh, .github | 임시 빌드, PR 증거 확인 | 터미널, CI | gh, codesign | 작동(코드 확인) | 확인된 문제 없음 | - | 있음 | P3 |

### 발견 사항과 처리 상태

| 번호 | 내용 | 처리 |
|---|---|---|
| F1 | P0 · 워커가 강제 종료돼도 열린 대화는 계속 "실행 중" — REPRODUCED | 검증 완료 |
| F2 | P0 · PID가 재사용되면 죽은 작업이 영구히 "실행 중" — REPRODUCED | 검증 완료 |
| F3 | P0 · 시작에 실패한 작업이 "시작 대기"에 갇힘 — REPRODUCED | 검증 완료 |
| F4 | P0 · 등록할 수 없는 실행 1개가 전체 목록을 막음 — REPRODUCED | 검증 완료 |
| F5 | P0 · projects.json에 백업·복구 경로가 없음 — REPRODUCED | 검증 완료 |
| F6 | P0 · 휴지통 비우기 도중 종료되면 복구 불가능한 항목이 남음 — REPRODUCED(중간 상태를 직접 구성) | 검증 완료 |
| F7 | P1 · 대기열 워커가 종료되면 후속 요청이 실행되지 않음 — REPRODUCED | 검증 완료 |
| F8 | P1 · 작업 수에 비례해 동기화가 느려짐 — REPRODUCED | 검증 완료 |
| F9 | P1 · 검색이 화면에 보이는 답변을 찾지 못함 — REPRODUCED | 검증 완료 |
| F10 | P1 · 손상된 턴 1개가 대화 전체를 막음 — REPRODUCED | 검증 완료 |
| F11 | P1 · 사용량 조회 실패와 초과가 정상값처럼 보임 — REPRODUCED(가짜 CLI) | 검증 완료 |
| F12 | P2 · 한도 대기 작업을 삭제할 수 없음 — REPRODUCED | 검증 완료 |
| F13 | P2 · 결과 폴더 문제를 "파일 없음"으로 처리 — REPRODUCED | 검증 완료 |
| F14 | P2 · 계획 단계 모델 설정이 실행 시 덮어써짐 — 저장·표시 REPRODUCED, 실행 INFERRED | 구현 완료 · 실제 적용 값을 표시하도록 변경 |
| F15 | P1 · setup.sh의 실행 중 확인이 교체 시점까지 유지되지 않음 — INFERRED | 검증 완료 · 임시 폴더에서 잠금과 교체를 시험했고 실제 설치는 미실행 |
| F16 | P2 · CLI 업데이트 대기에 상한이 없음 — INFERRED | 문제 발견 · 미수정(백그라운드 대기라 작업은 막지 않음) |
| F17 | P2 · 종료 시 앱 업데이트 실패가 보고되지 않음 — INFERRED | 검증 완료 · 실패 기록만 시험했고 실제 앱 교체는 미실행 |

## 문서·웹 검사 (18개)

| 기능 | 구현 위치 | 동작 | 접근 경로 | 의존 | 상태 | 문제 | 개선 | 테스트 | 우선순위 |
|---|---|---|---|---|---|---|---|---|---|
| PDF 생성 | doc-render.py:83 | sections→A4 PDF | 문서 작업 pdf | reportlab, NanumGothic | 문제 발견 | F1 글자 소실 | 글리프 검사·대체 글꼴 | figures, live_formats | P0 |
| DOCX 생성 | doc-render.py:120 | sections→Word | 문서 작업 docx | python-docx | 추가 검증 필요 | F5 제목 글꼴 | 테마 글꼴 속성 제거 | 있음(글꼴 없음) | P1 |
| PPTX 생성 | doc-render.py:168 | 표지·표·사례·비교·절차 배치 | 문서 작업 pptx | python-pptx | Quick Look 정상, PowerPoint 미확인 | F2 | run 단위 서식 | figures | P0 확인 |
| XLSX 생성 | doc-render.py:461 | 셀, 단일 범위 수식, 그림 | 문서 작업 xlsx | openpyxl | 문제 발견 | F3, F4, F12 | 수식 검증·표시 형식 | live_formats | P1 |
| MD/TXT | doc-render.py:64 | 텍스트 직렬화 | md/txt | 없음 | 정상 | 없음 | - | live_formats | P3 |
| 도표 | document_figures.py:19 | bar/line/flow/timing/paths/fields/image를 PNG로 | visual | Pillow, NanumGothic | 문제 발견 | F1, F6 | 숫자 서식 | figures | P1 |
| PPTX 텍스트 수정 | ppt-edit.py:131 | run 텍스트만 교체, 나머지 XML 대조 | 원본 PPTX 첨부 | lxml | 디자인 보존됨 | F7, F8. 노트·차트 글자는 편집 대상 아님 | 폭 기준 제한 | 전용 테스트 못 찾음 | P1 |
| PPTX/XLSX 레이아웃 검사 | layout_check.py:81 | 경계·높이·오류 셀 | platform.rs:573 | Pillow | 문제 발견 | F4, F7, F9 | 원본 대비 비교 | layout_full, figures | P1 |
| 배치 미리보기·라이브 | layout_check.py:11,143 | 최대 16장 근사 이미지 | document.rs:269 | Pillow | 정상 | 실제 글꼴 렌더 아님(문구로 고지) | - | live_formats | P2 |
| PDF/HTML 레이아웃 | LayoutProbe.swift:16,46 | 경계·빈 쪽·컨트롤 겹침 | platform.rs:565 | PDFKit, WebKit | PDF 실행 확인, HTML 미실행 | F1 미검출 | 원문과 추출 텍스트 대조 | 직접 테스트 못 찾음 | P1 |
| Office 첫 화면 | platform.rs:592 | qlmanage 썸네일 | 신규 문서만 | Quick Look | 동작 | 첫 쪽만. 차트가 든 합성 PPTX는 25초 초과 | - | 못 찾음 | P2 |
| 문서 검증·게시 | document.rs:314,427 | 렌더, 해시, 산출물 제한 | verify.rs:4 | 위 전체 | 계약 일치(코드 확인) | `passed`가 다시 열기만 의미 | 문구 유지 | Rust 단위 | P2 |
| 산출물 검사 | output/inspect.rs:578, archive.rs:418 | ZIP/XML/PDF/미디어 구조 | 게시 전 | native decoder | 코드만 확인 | 캐시된 t="e"만 오류로 봄 | F4와 함께 | output/tests.rs | P2 |
| 편집 점검 | production.rs:112 | 중복·누락 휴리스틱 | 프롬프트에 첨부 | 없음 | 코드만 확인 | 수식 점검 없음 | F3, F4 신호 추가 | 미확인 | P2 |
| 웹 검사 | web_probe.py:334(신) | 6화면, 단계, 자동 조작 | platform.rs:159 | Playwright | 문제 발견 | F10, F11, F13, F14, F17 | 아래 | browser_recording, browser_interactions | P1 |
| 플랫폼 테스트 | platform_worker.py:124 | 격리 Mac에서 도구별 테스트 | check-worker | 각 SDK | 문제 발견 | F15, F16 | 실행 건수 확인 | native_test | P1 |
| 네이티브 고정 테스트 | native_test.py:46 | SwiftUI 고정 앱 | verify.yml:59 | Xcode | 미실행 | - | - | CI | P3 |
| HTML 정적 계약 | artifact_check.py:8 | 오프라인 HTML 검사 | 호출처를 찾지 못함 | 없음 | 미사용 추정 | inspect.rs:152와 중복 | 제거 검토 | 못 찾음 | P3 |

### 발견 사항과 처리 상태

| 번호 | 내용 | 처리 |
|---|---|---|
| F1 | P0] PDF와 도표에서 ℃·㎡·Ω·μ·α·₂·①이 사라진다 — REPRODUCED | 검증 완료 |
| F2 | P0 후보] PowerPoint가 생성 PPTX의 크기·색·글꼴을 무시할 수 있다 — INFERRED | 추가 검증 필요 · XML 수정 완료, Microsoft PowerPoint 표시는 미확인 |
| F3 | P1] 지원하지 않는 수식이 글자로 저장되고 검사를 통과한다 — REPRODUCED | 검증 완료 |
| F4 | P1] 순환 참조와 빈 범위 수식이 통과하고 계산값이 저장되지 않는다 — REPRODUCED | 검증 완료 |
| F5 | P1] DOCX 제목이 지정 글꼴로 나오지 않을 수 있다 — INFERRED(XML은 확인) | 추가 검증 필요 · XML 수정 완료, Microsoft Word 표시는 미확인 |
| F6 | P1] 소수 값 하나로 문서 전체 생성이 실패한다 — REPRODUCED | 검증 완료 |
| F7 | P1] 원본에 있던 슬라이드 밖 요소 때문에 정상 수정이 실패한다 — REPRODUCED | 검증 완료 |
| F8 | P1] PPTX 수정의 길이 제한이 한글 폭을 고려하지 않고 넘침도 검사하지 않는다 — REPRODUCED | 검증 완료 |
| F9 | P1] 레이아웃 검사기가 죽어도 문서는 통과로 남는다 — 충돌 REPRODUCED, 상위 영향은 코드 확인 | 검증 완료 |
| F10 | P1] 신 web_probe가 정상적인 모달 화면을 실패로 판정한다 — REPRODUCED(신) | 검증 완료 |
| F11 | P1] 무한 루프 페이지가 실패가 아니라 "검사 건너뜀"이 된다 — 멈춤 REPRODUCED(구·신), 상위 영향은 코드 확인 | 검증 완료 |
| F12 | P2] XLSX 표시 형식과 입력 경계 — REPRODUCED(생성 통과), Excel 표시는 INFERRED | 추가 검증 필요 · 값과 서식 수정 완료, Microsoft Excel 표시는 미확인 |
| F13 | P2] 폼 제출·새 탭·confirm 단계가 항상 실패한다 — REPRODUCED(구·신) | 검증 완료 |
| F14 | P2] 누락 파일이 하나라도 있으면 실제 JS 오류가 경고로 낮아진다 — REPRODUCED(구·신) | 검증 완료 |
| F15 | P1] 테스트가 0건이어도 통과한다 — REPRODUCED(npm 실제, cargo·go는 출력 모사) | 검증 완료 |
| F16 | P2] Swift Testing만 쓰는 패키지는 성공해도 "건너뜀"이 된다 — 파서 REPRODUCED(출력 모사), 실제 도구는 INFERRED | 검증 완료 |
| F17 | P1] 신 web_probe의 새 단계를 Rust가 거부한다 — INFERRED(양쪽 코드 대조) | 검증 완료 |

