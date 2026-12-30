# Skills and tools / 스킬 및 도구

## English

Update the runner with `bash setup.sh remote` on the execution Mac or `bash setup.sh local` for Local, then rebuild the matching app. In the menu bar, open **⚙ → 스킬 및 도구**. In Remote, the MacBook edits settings on the selected SSH host. Local reads its own machine. No background monitor or new account is needed.

1. Select all projects or a project. Clear **전체 설정 사용** to create an independent override. Save changes before switching. Turn inheritance back on and save to remove the override. Settings apply to new runs. Refresh reloads from disk and discards pending edits.
2. **스킬** lists SKILL.md guides in the execution account's Claude, Codex, Agents and Antigravity skill folders. Enable trusted guides individually. Import a UTF-8 Markdown file (up to 96 KiB) with YAML front matter containing a simple `name: my-guide` and optional `description`. Reimport the same name to update its shared copy. A change requires enabling the new digest again. No scripts, sibling files or plugin permissions are imported. Enabled guide text can be sent to the selected AI. Do not include secrets.
3. Type `/` in the composer and select a name, or enter `/my-guide check these files`. Automatic matching uses names, descriptions and file hints. Up to three matching guides within the prompt budget are supplied per call. Provider guides apply only when that provider runs. Imported guides work across providers. The stage detail records supplied names. This does not control a CLI's own plugins.
   Type `/` to browse every discovered guide and `/team`. Filter by skill or provider (Claude, Codex/GPT, Antigravity/Gemini). Click a row or press Return to enable and insert it. The circle on the right toggles it without editing the message. Settings apply to the selected project, or to defaults outside a project. Duplicate names include their provider when inserted. Installed plugin skill folders are included. Esc closes the picker.

4. **Settings → AI & Models → Task allocation** defaults to Direct request. Existing project settings are preserved. Choose Auto to let an AI allocate work, Direct request for `/team`, or Off. Balance and Deep may send your request and limited code or attachment excerpts to other installed providers. The planner uses one call. Balance adds up to one specialist and Deep up to two. Deep can retry one failed assignment on a spare provider. Eco, single-provider setups and separately budgeted missions skip this extra dispatch. The specialists supply read-only findings. Expand activity to see participants. [Design](orchestration.md)
5. **도구** enables optional capabilities. The existing restricted shell handles workspace files and tests. GitHub uses the execution Mac's own `gh auth login`. It does not require an MCP bridge.

### Optional setup on the execution Mac

Replace `remote` with `local` and `lidrelay` with `lidrelay-local` for Local. Run only the installers you want.

```sh
bash setup-tools.sh remote browser
bash setup-tools.sh remote mcp
```

**17.0** · Update the runner with `bash setup.sh remote` or `bash setup.sh local` before using the live view. Open the task's work panel during a browser check. The video comes from the isolated tab, even when the Mac is locked. Take control to click or scroll, then Resume AI. Closing the viewer leaves automatic checks running. Disconnecting during manual control pauses input until explicit return or the 60-second session limit. Stop ends the browser check. Click and fill plans need one-time approval within five minutes even in Turbo. Password prompts stop the check. Do not enter secrets.

Auto permits read-only offline checks of workspace HTML. Public URLs still require approval in Auto. **Browser** uses Playwright Chromium in a fresh offline context. The runner can load a workspace HTML file or fetch a public HTTPS page once, without redirects. Inline interactions, text, overflow checks and a viewport screenshot are supported. Linked assets, signed-in browsing, additional network calls and full live web apps are outside this mode. Request screenshot.png as an output to download it. A screenshot can be passed to Codex for visual analysis.

**MCP** requires Node.js and npm. The installer adds an isolated third-party stdio bridge and read-only presets for [Figma](https://developers.figma.com/docs/figma-mcp-server/remote-server-installation/) and [Notion](https://developers.notion.com/docs/get-started-with-mcp). Registration does not authenticate your account. In a desktop terminal on the execution Mac, sign in only for the services you use. Then refresh settings, enable the connector and save.

```sh
cd ~/.local/share/lidrelay
./mcp-runtime/node_modules/.bin/mcp-remote-client https://mcp.figma.com/mcp
./mcp-runtime/node_modules/.bin/mcp-remote-client https://mcp.notion.com/mcp
```

To add another server, open **Skills and tools → Tools → Add** and enter a web address or a program on the execution Mac. **Load tools** starts the server once, reads the tool names and selects the ones the server marks as read-only. The mark comes from the server, so check it. Added servers stay off until you turn on the switch and save. Web addresses need the MCP install above. **Remove** also turns the server off in every project.

Servers can also be registered by hand in `mcp-servers.json` in that same directory (owner only, mode 600). Use `{"mcpServers":{"example":{"command":"/absolute/path/to/server","args":[],"tools":["lookup"]}}}`. Each invocation starts the configured executable as your account outside the project sandbox. Review the executable and arguments, keep credentials out of this file and use the connector's own login. Only named tools and filtered tool discovery are exposed. MCP always requires a separate approval, including in Turbo. Results are bounded text or structured data, and may be sent to the AI. Configuration changes require re-enabling. Access to external data depends on your account.

## 한국어

실행할 Mac에서 원격판은 `bash setup.sh remote`, 로컬판은 `bash setup.sh local`로 실행기를 업데이트하고 해당 앱도 다시 빌드합니다. 메뉴 막대 **⚙ → 스킬 및 도구**에서 원격판은 맥북으로 연결된 실행 Mac의 설정을 관리합니다. 로컬판은 현재 Mac에 저장합니다.

- **적용 범위**에서 프로젝트를 고른 뒤 **전체 설정 사용**을 끄면 해당 프로젝트만 바꿀 수 있습니다. 다시 켜고 저장하면 전체 설정을 따릅니다. 저장은 다음 작업부터 적용되고 새로고침은 미저장 변경을 취소합니다.
- **스킬**에서 신뢰하는 항목만 켜세요. 실행 Mac에 있는 각 서비스의 SKILL.md를 읽습니다. **가져오기**는 맨 위의 YAML에 `name: my-guide`가 있는 UTF-8 파일 한 개(최대 96KiB)를 공용으로 저장합니다. 같은 이름으로 교체하면 다시 켜야 합니다. 스크립트와 부속 파일은 복사하지 않습니다. 본문이 AI에 전달되므로 인증정보를 넣지 마세요.
- 입력창에서 `/`로 명령을 고르거나 `/my-guide 보고서 검토해줘`처럼 입력합니다. 자동 적용은 이름, 설명, 첨부 단서를 사용합니다. 호출마다 분량 안에서 최대 3개를 전달합니다. 제공자 전용 스킬은 그 AI가 참여하는 단계에서만 사용합니다. 작업 상세에서 전달한 이름을 확인할 수 있습니다.
- 입력창에서 `/`를 누르면 설치된 플러그인의 가이드를 포함해 발견한 스킬과 `/team`이 표시됩니다. 이름 또는 제공자(Claude, Codex/GPT, Antigravity/Gemini)로 검색하세요. 행을 클릭하거나 Return을 누르면 스킬을 켜고 입력창에 삽입합니다. 오른쪽 원은 설정만 바꿉니다. 현재 프로젝트에 저장되며, 프로젝트 밖에서는 기본 설정에 저장됩니다. 이름이 겹치면 명령에 제공자가 붙습니다. Esc로 닫을 수 있습니다.
- **설정 → AI 및 모델 → 작업 분배**는 직접 요청이 기본입니다. 기존 설정은 유지됩니다. 자동은 AI가 분배하며 직접 요청은 `/team`을 입력할 때만 동작합니다. 끔을 선택하면 추가 분석을 하지 않습니다. 요청과 일부 코드 및 첨부 자료가 실행 Mac에 설치된 다른 제공자에게도 전달될 수 있습니다. 분배에 1회, Balance는 최대 1개, Deep은 최대 2개의 분석을 추가하며 Deep은 여유 제공자가 있으면 실패한 분석을 한 번 재시도합니다. Eco, 단일 제공자 환경, 별도 목표 예산 작업은 추가 분배를 건너뜁니다. 작업 과정에서 참여한 AI와 질문을 확인하세요.
**17.0** · 실행 Mac에서 `bash setup.sh remote` 또는 `bash setup.sh local`로 실행기를 업데이트하세요. 브라우저 검사 중 작업 과정 패널에서 잠긴 Mac의 독립 탭을 볼 수 있습니다. ‘직접 제어’로 클릭·스크롤하고 ‘AI 재개’로 돌려주세요. 창을 닫아도 자동 검사는 계속됩니다. 직접 제어 중 연결이 끊기면 명시적으로 제어를 반환하거나 60초의 세션 한도에 도달할 때까지 입력이 멈춥니다. 중지 버튼은 웹 조작을 종료합니다. 클릭·입력이 있는 계획은 터보에서도 5분 안에 한 번 승인해야 합니다. 암호 입력 화면에서는 검사를 중단합니다. 비밀정보를 입력하지 마세요.

- **도구**는 위 설치 명령 중 원하는 기능만 실행 Mac에서 준비한 후 켭니다. 격리 브라우저는 HTML이나 공개 HTTPS 페이지 한 건의 입력·클릭·화면 캡처를 지원합니다. 로그인, 추가 통신과 외부 리소스는 차단됩니다. 결과 파일로 screenshot.png를 요청하세요. 기존 작업 폴더 명령과 테스트, GitHub CLI 연동은 별도로 유지됩니다.
- MCP 서버는 **스킬 및 도구 → 도구 → 추가**에서 웹 주소나 실행 Mac의 실행 파일로 추가합니다. **도구 불러오기**는 서버를 한 번 실행해 이름만 읽고, 서버가 읽기 전용으로 표시한 도구를 미리 선택합니다. 이 표시는 서버가 제공하므로 직접 확인하세요. 추가한 뒤 스위치를 켜고 저장해야 사용됩니다. 웹 주소는 위의 mcp 설치가 필요합니다. 제거하면 모든 프로젝트에서 꺼집니다.
- Figma·Notion은 위 로그인 명령 중 필요한 것만 실행 Mac의 데스크톱 터미널에서 실행하세요. 등록 후에도 로그인과 설정 활성화가 필요합니다. 로컬판 경로는 `~/.local/share/lidrelay-local`입니다. MCP 서버는 사용자 계정 권한으로 실행되므로 신뢰하는 실행 파일과 도구만 등록하세요. 결과가 AI에 전달되며 Turbo에서도 호출할 때마다 승인을 받습니다.
