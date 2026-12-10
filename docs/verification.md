# Plans and platform checks

## English

In the composer profile menu, choose **계획 먼저 검토** (⌘⇧Return). The planning provider receives your request and attachment names. It does not read their contents during preview. Generation uses your account quota and may fall back to another provider on quota exhaustion. Edit, add, remove or reorder steps and answer the questions. **계획대로 실행** submits the combined request under your existing permissions. Cancelling leaves the task unsubmitted. Ordinary Send still works.

During the code pipeline, open the task details and look for **플랫폼 검사**. A passing syntax check does not establish UI behavior. Each detected target reports passed, failed, partial or skipped. Failures feed the existing bounded revision loop. Screenshots are stored in the private run directory and fetched individually. Selected images may be sent to the review model. Exclude sensitive data.

- For a self-contained site, enable the isolated browser under **⚙ → 스킬 및 도구 → 도구** on the execution Mac. The browser runtime must be installed as described in [tools](tools.md). Chromium loads the shallowest index.html offline, at 390, 768 and 1440 pixels in light and dark mode. It checks horizontal overflow, script errors and possible control collisions. It samples JS heap when available. PNG hashes show changes across rounds, without grading the design.
- Add the following optional `lidrelay.ui.json` at the project root. Use up to eight steps. Selectors must identify a unique element. Without steps the browser only checks rendering. Server APIs, external fonts, binaries, bundled source requiring compilation and signed-in flows can require a separate test environment.
- Native and framework checks use the optional worker below. They run the tests the project supplies. UI coverage, device variants and assertions depend on those tests. A successful command alone cannot establish full test coverage.

```json
{"steps":[{"fill":"#title","value":"Example"},{"click":"#save"},{"visible":"#result"},{"text":"Example"}]}
```

## 한국어

입력창 프로필 메뉴에서 **계획 먼저 검토**(⌘⇧Return)를 선택하세요. 미리보기에는 요청과 첨부 이름만 쓰며 모델 사용량이 차감될 수 있습니다. 단계 순서와 내용을 수정하고 질문에 답한 뒤 **계획대로 실행**을 눌러야 작업이 등록됩니다. 기존 권한 정책이 유지됩니다. 일반 전송도 그대로 사용할 수 있습니다.

개발 작업의 **작업 상세 → 플랫폼 검사**에서 통과, 실패, 일부 확인, 미실행을 구별합니다. 실패 내역은 기존 재작업 절차에 전달됩니다. **화면**을 누르면 한 장씩 불러옵니다. 화면 일부가 검토 모델에 전달될 수 있으므로 민감한 자료를 제외하세요.

- [격리 브라우저 설치](tools.md) 후 **⚙ → 스킬 및 도구 → 도구**에서 켭니다. 가장 상위에 있는 index.html 한 개를 390·768·1440px, 밝게·어둡게 검사합니다. 위 JSON을 프로젝트 루트에 두면 입력·클릭·표시 확인을 최대 8단계까지 수행합니다. 설정이 없으면 렌더링만 확인합니다. 화면 변경 수는 이전 회차와 PNG 해시를 비교한 값입니다.
- 서버나 외부 리소스가 필요한 앱, 빌드가 필요한 소스, 로그인 흐름은 별도 환경이 필요할 수 있습니다. 네이티브 앱은 프로젝트가 제공하는 테스트 범위까지 검증합니다. 구문 검사만으로 기기 동작을 확인할 수 없습니다.

## Optional isolated worker / 격리 실행기 연결

**Installing this bridge authorizes sending filtered project source to your worker and running project code there.** Use a dedicated disposable VM with no credentials, host mounts or external network access. Restrict CPU, memory, disk and run time. The example SSH bridge is transport only. The worker itself does not provide isolation. Never point it at a personal account or a persistent development Mac.

**연결하면 필터링한 소스가 테스트 머신으로 전송되고 프로젝트 코드가 실행됩니다.** 호스트 폴더·인증 정보·외부 네트워크가 없는 일회용 VM에서 자원과 시간을 제한하세요. SSH 예제는 전송만 담당합니다. 개인 맥에서 직접 실행하지 마세요.

1. On the disposable VM, preinstall SDKs, dependencies and this repository's `platform_worker.py` in the worker user's home. Set any required environment variables there. Configure a pinned SSH alias `lidrelay-test-vm` on the execution Mac. / 격리 VM에 SDK·의존성과 작업자 홈의 스크립트를 준비하고 실행 맥에서 SSH 호스트 키를 확인하세요.
2. Install the example bridge on the execution Mac only after checking the destination. / 실행 맥의 설치 경로를 확인한 뒤 예제 연결기를 설치하세요.

```sh
base="$HOME/.local/share/lidrelay"  # Local edition uses lidrelay-local
install -m 700 docs/check-worker "$base/check-worker"
```

3. Remove the bridge to disable forwarding. A custom owner-only executable receives one snapshot file with `platform` and `files` and returns JSON such as `{"status":"passed","note":"12 assertions"}`. A custom adapter may return `images` with PNG basenames written to its working directory. / 연결 파일을 제거하면 전송이 중지됩니다. 기본 SSH 예제는 검사 요약만 반환합니다.

| Target | Worker requirements |
|---|---|
| iOS, macOS | Full Xcode and test scheme (set LIDRELAY_TEST_SCHEME if needed), installed iPhone simulator for iOS. Swift packages on macOS use swift test. |
| Android, Flutter | Gradle and a single dedicated emulator with ANDROID_SERIAL=emulator-N for connectedAndroidTest, or a prepared Flutter project for flutter test. |
| Web, Node, desktop | npm test, or offline Cargo tests for Tauri. |
| Other projects | SwiftPM, Go, Rust, JVM, .NET, Python unittest, Ruby Rake and CMake/CTest adapters. |

The input is a filtered UTF-8 source snapshot, up to 2,000 files including changes and 12 MiB. Binary assets, signing material, hidden files, dependencies and some manifests are excluded. Complex workspaces may need a custom adapter with a trusted prebuilt base. CPU time and peak RSS refer to child processes in the test worker. / 원본은 최대 2,000개·12MiB의 선별한 텍스트입니다. 바이너리나 인증서 등이 필요한 프로젝트는 별도 준비가 필요합니다. CPU와 최대 RSS는 검사 자식 프로세스 기준입니다.
