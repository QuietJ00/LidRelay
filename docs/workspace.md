# Workspace guide · 작업실 사용법

## English

**Composer → profile → Review plan first** opens an editable checklist. Each step becomes a criterion when Goal mode is enabled. Replace vague steps with observable outcomes. The final model must cite actual candidate excerpts, with a passing check and independent review for pipeline work. A matching excerpt is supporting evidence, not proof of arbitrary behavior. Missing evidence can trigger the existing bounded revision loop. Tool actions are never replayed just to satisfy a goal.

**Debate** asks available providers for separate proposals and anonymous critiques before synthesis. Two responding providers are required. Proposals and critiques can add up to six calls. Preview generation is separate. Missions replace optional helper fan-out for that request. The time and call limits gate new model calls, including retries and source reads. A running external command can finish after the deadline. Inspect results under Task details.

**Auto** selects Eco, Balance or Deep using task length, attachments and task terms. Existing provider routing uses quota and recent observations when available. Explicit stage assignments still take precedence. The plan preview uses Deep for Auto. Ordinary Send remains available.

**Projects → Memory** offers suggestions from previous decisions, detected platforms, revision history and outstanding items. Check the source ID. Only notes added and saved become shared context. Edit or remove a note in the same field and save.

**Search** uses the existing sidebar. Enter two or more characters to include message content, attachment names and candidate text. Up to 60 matches among the latest 500 turns are returned. Archived tasks appear in Archive. Binary contents and raw logs are excluded. Use the task menu or right-click a request to branch from a completed turn, or copy its request into a new draft. Branches inherit the selected result and reference context. Duplicates copy the prompt and profile without reattaching files or inheriting approvals.

**Task details → Compare** displays compatible screenshots from the previous round or parent. Drag the slider or choose Difference. Equal-size PNGs are required. The comparison highlights pixel differences including benign effects such as font rendering.

**Settings → Environment and app settings** checks tools on the execution Mac. Open from a development task to prioritize relevant tools. Installation requires confirmation and a supported Homebrew formula. Xcode, device images, account sign-in, project dependencies and the [isolated worker](verification.md) require separate setup. Detection checks executable availability, not full SDK compatibility.

**Language and updates** are under App. Select System, Korean or English and relaunch. Some server diagnostics and generated content keep their original language. Automatic updates are opt-in. The app checks on launch, verifies a signed archive for its bundle ID and installs on quit. Manual checks prompt before installation. A source commit without signed assets is not a release. Upgrade the execution Mac separately with the original setup command. Keep your current settings.

## 한국어

- **입력창 → 프로필 → 계획 먼저 검토**에서 목표 모드와 교차 토론을 선택합니다. 목표로 쓸 단계를 결과로 확인할 수 있는 문장으로 고치세요. 코드·문서는 결과물의 인용 근거, 실제 통과한 검사, 독립 검토를 함께 확인합니다. 문구 일치만으로 기능 전체를 증명할 수는 없습니다.
- **교차 토론**은 두 제공자 이상이 제안과 반론을 주고받으며 최대 여섯 번의 추가 호출을 사용합니다. 목표·토론 중에는 일반 하위 분석을 중복 실행하지 않습니다. 시간·횟수 한도는 계획 생성 이후 새 모델 호출에 적용됩니다. 이미 시작한 명령은 한도를 지나 종료될 수 있습니다.
- **Auto**는 요청 내용과 첨부를 기준으로 프로필을 고릅니다. 단계별 담당자를 직접 지정하면 그대로 우선합니다. 계획 미리보기는 Deep으로 실행합니다.
- **프로젝트 → 기억**에서 기술·설계·해결 기록·남은 일 후보를 검토하세요. 추가한 뒤 저장한 내용만 다음 작업에 공유합니다. 수정과 삭제도 같은 편집창에서 합니다.
- **통합 검색**은 두 글자부터 요청·답변·첨부 이름·결과 코드에서 최근 500회 중 최대 60개 일치 항목을 찾습니다. 보관한 작업은 보관함에서 조회하세요. **여기서 분기**는 선택한 결과와 참고 자료를 이어받습니다. **요청 복제**는 원문과 프로필만 새 초안으로 복사합니다. 이전 권한은 승계하지 않습니다.
- **작업 상세**에서 같은 이름·크기의 이전 화면과 현재 화면을 슬라이더 또는 픽셀 차이로 비교합니다. **개발 환경 확인**은 프로젝트 관련 도구를 먼저 보여줍니다. 지원하는 Homebrew 도구만 확인 후 설치합니다. Xcode·기기 이미지·프로젝트별 의존성·격리 실행기는 따로 준비하세요.
- **환경 및 앱 설정 → 앱 설정**에서 언어와 자동 업데이트를 선택합니다. 언어 변경은 다시 열 때 적용됩니다. 일부 서버 진단과 생성 결과는 원문을 유지합니다. 자동 업데이트는 실행 시 확인하며 서명된 새 앱이 있을 때 종료 시 교체합니다. 실행기 업데이트는 원래 설치 명령을 별도로 사용합니다.

## Release maintainers

Follow [the release checks](../CONTRIBUTING.md#release-gate) on the reviewed revision. Run `bash release.sh PR_NUMBER` on clean main and use only the two archives in the new staging directory. Standalone `--package` ZIPs are for testing. Use the corresponding bundle ID (`org.lidrelay.local` or `org.lidrelay.desktop`) as the basename for both release assets. Sign the exact ZIP with the offline Ed25519 key matching the pinned public key. Publish only the ZIP and JSON to a stable GitHub Release. Never commit the key. Forks must set their own public key and release URL before distribution.

```sh
swift SignUpdate.swift "$KEY_OUTSIDE_CHECKOUT" "$ID.zip" "$BUILD_NUMBER" "$ID" > "$ID.json"
```

## Run controls · 실행 제어

With a compatible runner the empty composer shows Stop while running and Resume after interruption. A stop applies to one attempt. External requests in flight may already have completed. Ambiguous operations cannot be automatically replayed. Additional instructions are checked before an agent executes a proposed action. Use the response retry arrow to prepare a new branch and select a profile before sending. Claude Code, Codex and Antigravity send live previews when a direct answer, finish or final synthesis uses the expected JSON prefix. Short responses may arrive in one event. The final result replaces the preview.

새 실행기에서 입력창이 비어 있으면 실행 중에는 중지, 중단 후에는 재개 버튼이 표시됩니다. 외부 요청이 이미 전송되어 처리 여부를 알 수 없으면 재실행하지 않습니다. 추가 지시는 에이전트가 제안한 작업을 실행하기 전에 확인합니다. 답변 아래의 다시 답변 버튼으로 별도 분기를 준비하고 프로필을 선택한 뒤 전송할 수 있습니다. Claude Code·Codex·Antigravity의 답변 또는 최종 정리 형식이 확인되면 작성 중인 본문을 표시합니다. 짧은 답변은 한 번에 나타날 수 있습니다.
