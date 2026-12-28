# 16.0.0 업그레이드 계획

## 구조

SwiftUI 앱 → Python 브리지(`menu-submit.py`, `ref-process.py`) → Rust 실행기(`runner/`) → AI CLI 3종(Claude Code, Codex, Antigravity).
로컬판은 이 Mac에서, 원격판은 SSH로 연결한 Mac에서 실행합니다. 문서와 웹 검사는 실행 Mac의 별도 Python 환경에서 돌아갑니다.

| 계층 | 맡은 일 | 주요 파일 |
|---|---|---|
| 앱 | 입력, 목록, 미리보기, 내려받기, 설정 | `Compose.swift` `Library.swift` `Dashboard.swift` `Downloads.swift` |
| 접수 | 첨부 추출, 프로젝트 묶음, 접수증 | `menu-submit.py` `ref-process.py` `receipts.py` `runner/src/intake/` |
| 배분 | 난이도 판단, 모델 선택, 대체, 한도 | `runner/src/routing/` `runner/src/provider.rs` `runner/src/runtime.rs` |
| 작성·검증 | 계획, 작성, 검토, 최종 판단, 수정 | `runner/src/pipeline/` `runner/src/agent.rs` `runner/src/guard.rs` |
| 결과 | 문서 생성, 검사, 게시 | `doc-render.py` `web_probe.py` `runner/src/output/` |
| 상태 | 목록, 동기화, 휴지통, 검색, 기록 | `runner/src/dashboard/` |

## 우선순위와 진행

| 순위 | 범위 | 상태 |
|---|---|---|
| P0 | 데이터 손실, 강제 종료, 잘못된 성공 판정, 개인정보 | 검증 완료 |
| P1 | 답변 품질, 첨부, 협업, 속도, 문서·코드, 복구 | 검증 완료(실제 계정과 원격 Mac은 추가 검증 필요) |
| P2 | 화면, 접근성, 신규 기능 | 구현 완료 |
| P3 | 설치 원자성, 정리, 문서 | 구현 완료 |

## 신규 기능 선정

| 후보 | 결정 | 이유 |
|---|---|---|
| 전체 프로젝트 ZIP | 구현 | 바뀐 파일만 받으면 이미지와 모델을 직접 합쳐야 했습니다. |
| 대화 내보내기 | 구현 | 대화를 앱 밖에 보관할 방법이 없었습니다. |
| 요청 템플릿 | 구현 | 같은 요청을 반복해서 입력해야 했습니다. |
| 모델별 사용 기록 | 구현 | 이미 저장된 기록만으로 실패율과 시간을 보여 줄 수 있습니다. |
| 프로젝트 기억, 대기열, 통합 검색, 버전 비교·복원, 작업 중 추가 지시 | 제외 | 이미 있습니다. 중복해서 만들지 않고 결함만 고쳤습니다. |
| 예약 실행 | 다음 버전 | 사용자가 없을 때 유료 사용량을 쓰므로 승인 방식을 먼저 정해야 합니다. |
| 금액 표시 | 제외 | CLI가 요금을 보고하지 않아 추정치가 됩니다. |

## 승인 없이는 하지 않는 일

설치된 앱 교체, GitHub 푸시와 배포, PR, 유료 모델 호출, 원격 Mac 작업, 인증 정보 변경.
