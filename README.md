<p align="center"><img src="docs/icon.png" width="88" alt=""></p>
<h1 align="center">LidRelay</h1>
<p align="center">Let LidRelay assign work or choose a single AI. Run on this Mac or let another Mac keep working after you close the lid.</p>
<p align="center"><a href="#english">English</a> · <a href="#한국어">한국어</a> · <a href="docs/english.md">Setup guide</a> · <a href="docs/usage.md">사용법</a></p>

## English

**17.7 · Verified downloads** — In agent and single-owner code runs, the AI can request one public file at a time. Review the full address and choose Download and continue. Even Turbo waits for confirmation. Files stay read-only for this run and are not installed or bundled. Shell networking stays off. Direct HTTPS only, without credentials or queries. SafeTensors up to 512 MiB requires a SHA-256 pin or a Hugging Face published digest. PNG/JPEG/PDF up to 32 MiB require a pin. UTF-8 TXT, Markdown, CSV, TSV, JSON and JSONL up to 8 MiB allow an unpinned download with a recorded digest. Up to eight files per run. Verify the publisher and license yourself. Format checks and a matching hash do not certify safety.

**17.5 · Android builds** — Ask for a debug APK in an Android code task. With Homebrew Gradle 8 and OpenJDK 17, the runner supports an app module targeting compile SDK 35 or 36. Approve once to install missing Google packages and resume the build. Only the fixed build toolchain is prepared online. Project scripts run offline with a fresh cache, so extra dependencies may prevent a build. The runner checks the APK signature before delivery. This does not test the app on a device. Completion checks also cover requested file formats, names, counts and failed verification.

**17.4 · Developer tools** — Both installation paths reuse cached Homebrew bottles (up to 2 GiB retained). Official checksums and GitHub attestations are checked again. Up to three packages are verified concurrently. Installation stays sequential. Local fingerprints detect changes since the first check, including changes by other installers. A network connection is still required.

**17.3 · Live task network** — See which AI is working and how the agents exchange messages. Enlarge the network, place it above or behind the conversation, or hide it. It disappears when execution stops.

**17.2 · Slides are checked on screen** — The runner draws a finished PowerPoint file and the reviewer checks its layout and content in one call. Word and Excel get their first screen when macOS can draw it. Charts and fonts in the slide preview are approximate. Steps that use Codex now continue one conversation instead of sending the whole context again.

The AI that does the work now decides whether it needs a reviewer. After reading the material it names the mistake most likely to survive, how it can check for it alone, the impact of an error and any open conflicts in the material. The file format and topic words do not decide. A clear deck or workbook can finish with one AI and a single look at its layout. A review is added when the author gives no usable judgment or no record of its check, when errors repeat, or when an external service is changed. Task details show the decision and its reason. Write "cross-check" to get a review. If you ask to go without one, the AI follows that when it can check the result itself. A review is still added for the reasons above. Project code tasks always keep their review.

The working AI can hand one part of a task to a chosen AI and turn on only the built-in features that the part needs: web search, sub-agents or reading the work folder. Claude and Codex offer all three. Before it starts, it also decides how to distribute the work: alone, part by part in order, or up to four independent parts at the same time. It splits only when the parts need nothing from each other and are large enough to repay another AI call, then combines the results itself. When parts must agree or can correct each other, Claude, GPT and Gemini also write to each other directly while they work, and the network view connects them. An exchange has at most 12 messages per AI, and every message is kept in the job record. For this, LidRelay adds one entry, `lidrelay_peers`, to the Antigravity settings of the Mac that runs the job when it is first needed. It keeps the other entries and offers no tools outside an exchange. To remove it, run `agy mcp remove lidrelay_peers`. If all three AIs take part, none is left for an independent review. When only the working AI wanted one, the result ends as checked by each other and says so below the answer. When you asked for a review, an outside service was changed, errors repeated or files were made, it stays marked as not reviewed. Task details show the choice and its reason. Built-in search follows the permission mode. Claude reads only the work folder. Codex reads in a read-only sandbox without network that can also read other files on the Mac, so it never gets search in the same part. The apps, plugins and MCP servers that you connected to Codex itself stay closed in LidRelay jobs, because they would act without these approvals and records. Commands, file changes and outside changes still run through LidRelay with its sandbox, approvals and records.

The live workspace shows the task as a network of LidRelay, the AIs and the tools. Light moves along a link only while the runner reports work there. Sub-agents that Codex or Claude starts appear above it with their task and state. Antigravity does not report its agents. Select a part to see its recent steps. With Reduce Motion on, working links are highlighted without movement.

**17.1 · One owner, one review** — One AI edits, runs and measures a code task, then a different AI reviews it once. The first project command in a task asks for approval. [How it works](docs/orchestration.md).

**17.0 · Live web** — Watch the isolated browser from the work panel even on a locked execution Mac. [Setup and limits](docs/tools.md). Controlling the physical desktop requires authentication on that Mac for each session. The updated helper may prompt again for macOS permissions.

**Computer Use** — Open from the attachment menu or right-click the menu bar icon. Remote streams the signed-in Mac’s primary display over SSH (H.264, no audio). On that Mac allow Screen Recording for LidRelay Control, reconnect, then allow Accessibility for control. Start Control enables clicks, vertical scrolling and basic keys. Close the window to disconnect. Local uses Accessibility directly on this Mac.

Apple Screen Sharing can be closed if the remote Mac has an unlocked desktop and an active display. If macOS locks the desktop, LidRelay waits for unlock. Remote control starts in view-only mode after reconnecting. Compatible app updates retain the installed control helper. Replacing that helper may require macOS permission again.

AI suggestions are optional. The active model or routing profile receives your goal, control labels and recent action labels via the configured runner. Labels may contain private data. The app omits field values and screenshots. Choose one suggestion or up to five in the same window. Each action requires a click. Cancel stops pending suggestions and does not undo a completed action. The activity rows in chat show recorded steps for each provider in event order, not elapsed time or percentage complete.

**16.3.0 schedules and comparison** · Schedule a request daily, on chosen days, at an interval or once. Each run starts a new conversation or continues one, always with manual approval, and uses AI quota. The execution Mac must be on and logged in. While a schedule is enabled, a background item is registered there. Compare the answers of two or three AIs side by side and continue with one of them. Update the app and the execution Mac together.

**16.2.1 live web screens** · While a page is being changed, its previous screens stay visible and are marked as an earlier version. Later versions are captured too, up to 12 per task, and so is the delivered page. The last screens stay after the task ends. For general tasks, the work panel says why when web screens are off. A task that fails again after a retry returns to the attention list.

**16.2.0 status and next steps** · The sidebar separates running, needs review, failed and finished tasks, and can list only the ones to look at. A running task shows its current step and elapsed time. Retry a failed task as a new draft or with another AI. Requests to Antigravity are no longer passed as process arguments, which other users of that Mac could read. Solo mode adds Claude Fable and Codex fast mode. Update the app and the execution Mac together.

**15.2.0 automatic routing** · For short, self-contained calculations and transformations, Auto can reconcile results in one response. The runner checks explicit output constraints and uses prior checks and counterexamples to target repairs. Explicit second-reader requests retain review. Recoverable formatting errors in direct answers are handled locally. Select Auto for work distribution. Self-contained replies can use one provider. Bounded work can keep final review without a planning call. Larger requests use a planner to assign complementary roles within the profile and available providers. Use /team to request collaboration where enabled. Eco keeps its helper limit. Solo stays pinned. Update the client and worker together.

**14.0.0 production and review** · A timed-out visual assignment can be reassigned once with its images to an eligible collaborator. This may use additional quota. Changed, successfully checked outputs with new independent findings can receive one final correction and recheck beyond the normal staged profile. Repeated issues, explicit mission limits and unresolved decisions still stop the run. Review the delivered file and author any sections reserved for you.

**Live workspace** · Open the current stage in chat to see active workers, completed draft sections, changed file summaries and available inspection images. Use the arrows to pause following text and compare revisions when available. Send changes through the chat box. Published PPTX files use a network-disabled LibreOffice conversion when available and fall back to Quick Look. During composition, new decks show approximate slide images. PDF and Word show the last page of a PDF rendering of the active section. Spreadsheets sample the header and up to eleven recent rows across six columns, without evaluating formulas. Plain text and Markdown use excerpts. Supported source changes show up to five lines after a write. These previews depend on streamed structured content and the worker document runtime. Drafts are temporary. The viewer reads the existing stream without calling a model. Specialists can contribute components and proposed tests across tasks. Agent runs show file metadata and selected text excerpts after a successful write. With browser checks enabled, up to three standalone HTML revisions get offline viewport checks. A screenshot does not establish that a control works. Update both the app and worker.

**11.0.0** · The worker now carries a quality brief through creation, revision and review. Interrupted document jobs expose verified working files. New presentations can combine credited photos, editable tables and speaker notes. Layout previews approximate up to 16 slides and do not replace a review in the target app. Update the worker with the app.

**10.0.3** · Fixes document delivery and preview paths, including older saved runs. Update the worker on the execution Mac, then resume any affected run. In the remote app, choose **Authenticate in Terminal** and leave **Save passphrase in Keychain** selected to reconnect after a restart. Clear it for one-hour SSH agent access. The local edition never uses SSH.

**10.0.2** · When moving a conversation to Trash, keep its draft as a new task or discard it. If SSH authentication fails, choose **Authenticate in Terminal** in the remote app. LidRelay checks the connection again when Terminal finishes. This update also fixes navigation after sending, stale download indicators and model selection with limited catalogs.

**10.0.1** · Fixes manual and automatic CLI updates. Upgrade the worker on the execution Mac, then retry any failed update in Settings → Developer tools.

**10.0.0** · Local passage search, team token budgets, document checks, research discovery, selection edits, isolated candidate checks, side chat, capture, dictation and ratings. [Usage and limits](docs/roadmap.md)

**9.0.0** · Edit selected changes and preview HTML offline. Use `/research` with public URLs to cross-check sources. Search project files, compare scoped parallel proposals, select files to undo and let the planner assign image review. [Usage and limits](docs/roadmap.md).

**8.5.0** · Solo shortcuts for simple questions, compact repeated context and per-stage CLI token counts in task details. Goal mode can stop before the next step at a reported token threshold. This includes cache, excludes separate calls and may overshoot within a step. Missing usage is not estimated.

**8.6.0** · Visual inputs for Solo on Claude Code and Antigravity alongside Codex. See per-image observation notes in task details. A note indicates a referenced image, not certification of correctness. Claude uses image blocks. Antigravity uses temporary read-only copies with successful read events required. Both paths have an 18 MiB per-call image budget.

**8.4.0** · Switch between **Orchestrator** and **Solo** in the composer for this conversation, or set a default in **Settings → AI & Models**. Pick GPT via Codex, Gemini via Antigravity or Claude via Claude Code, then choose the model and supported reasoning effort. Only the selected AI receives the task. There is no cross-provider fallback or independent AI review. Model lists come from the execution Mac. Sign in there and refresh the list. Install the matching runner for Solo and faster, event-driven updates.

**8.3.0** · Claude Code, Codex and Antigravity can stream answers in the open conversation. The orchestration and permission checks now run in Rust.

**Upgrading from 7.x** · Wait for jobs to finish and update the worker first. Install stable Rust on the execution Mac, then run `bash setup.sh local` or `bash setup.sh remote` there from the matching source. App updates only replace the Mac client. Keep your existing projects, credentials and model settings.

[Changes and limits](docs/roadmap.md) including run controls, source excerpts, editable copies, parallel code proposals, browser replay, interactive HTML and project styles. Use a matching runner on the execution Mac.

**7.6.3** · Specialist time limits now account for workload, model and input size. Recent output can extend a call up to a hard limit. Eligible analyses can be reassigned once. Update the runner from this version with `bash setup.sh local` on the local Mac or `bash setup.sh remote` on the remote Mac.

**7.6.2** · Queued and running jobs now use the same gentle rotation speed in the menu panel. The conversation header also shows when a job is queued.

**7.6.1** · Restores the developer tools list and simplifies settings in both editions.

**7.6.0** · If a missing development tool blocks an agent or a coding stage, the model can request installation. Confirm the exact packages on the execution Mac in the conversation. Even Turbo requires confirmation. The runner checks official Homebrew core bottles, SHA-256 and GitHub build provenance for packages and dependencies before installation. It resumes the same checkpoint after success. Verification failure requires another decision. These restrictions also apply to Settings. Upgrades with installed dependents are blocked. Before first use, install [GitHub CLI](https://cli.github.com/) separately on the execution Mac and run `gh auth login` and `gh auth status`. External taps, source builds and casks are excluded. A host install does not guarantee SDK, simulator or sandbox compatibility. Update the runner too.

**7.4.1** · Empty package markers and unreadable entries are listed in Task details → Attachment details. Usable files continue through intake. Protected paths, sensitive content and unsafe archives can still block submission.

**7.4** · Attachment reviews retain visual references and earlier analysis across steps. Linked PowerPoint speaker notes can be sent to the selected AI providers. Update the app and run `bash setup.sh local` on the Local Mac or `bash setup.sh remote` on the SSH host from the same source version. Choose **Settings → AI & Models → Task allocation** to control collaboration globally or by project.

[Workspace guide · goals, debate, search, branching and updates](docs/workspace.md#english)

[Review plans and test across platforms](docs/verification.md)

[Skills, AI collaboration, browser checks and MCP setup](docs/tools.md)

LidRelay connects **Claude Code, Codex and Antigravity** in a configurable macOS pipeline. Start a project, attach files and send one request. Each stage receives the work from the previous stage. Follow progress, handle approvals and preview the result in one window.

| Stage | Example assignment | What happens |
| --- | --- | --- |
| Plan | Claude Code | Read the request and propose a solution |
| Implement | Codex | Build on the plan and produce a candidate |
| Independent review | Antigravity | Check the candidate and flag issues |
| Sign-off | Claude Code | Evaluate the result and decide whether to revise |

Choose a base model and reasoning effort for each provider under **Settings → AI & Models**. Eco, Balance and Deep can all use lighter models for simple work. Reviews retain previous overrides until you edit that provider. Code authors cannot approve their own changes.

**17.6 · Android app preview**

Open a trusted APK (up to 32 MiB) in the side panel and select **Run in Emulator**. Click, drag, or scroll inside the phone. Use the controls below it for Back, Home, Recents, and reopening the app. Stopping the emulator or closing the panel discards the temporary device and its data. Network access in the device is disabled by default.

The execution Mac needs Android Emulator, Android SDK Platform-Tools and a default or Google APIs ARM64 system image (numeric API 30 or later). LidRelay looks for the SDK at `~/.local/share/lidrelay-preview/sdk` and then `~/Library/Android/sdk`. In remote mode, install these on the remote Mac. Screen and input travel over SSH.

### Run here or hand off to another Mac

- **[Local](docs/english.md#local)** runs on the Mac in front of you. No SSH setup is required. Keep this Mac awake while it works.
- **[Remote](docs/english.md#remote)** lets you start a task on a Mac mini at home from your MacBook over SSH. Once the job ID appears, close the lid and take your laptop with you. The Mac mini keeps working while awake. Reconnect to handle pending approvals, preview files and download results. A job that needs approval waits for your decision.

The interface is available in Korean and English. The [English guide](docs/english.md) covers setup, [model choices](docs/english.md#pipeline-settings), [usage meters](docs/english.md#usage-meters) and updates.

Build from source on Apple Silicon with macOS 14 or later. Sign in to the CLIs on the execution Mac. Requests and attachments may reach multiple AI services. Provider charges may apply. This independent project uses the [MIT license](LICENSE) with separate [third-party notices](THIRD_PARTY_NOTICES.md) and [branding terms](BRANDING.md).

## 한국어

**17.7 · 외부 파일 다운로드** — 자율 실행과 단일 담당 코드 작업에서 AI가 파일별로 승인을 요청합니다. 출처를 확인하고 ‘다운로드 후 계속’을 누르세요. 터보에서도 직접 승인이 필요합니다. 실행 명령의 인터넷 연결은 계속 차단되며 받은 파일은 이 작업에서만 읽을 수 있습니다. 자동 설치하거나 앱에 포함하지 않습니다.

인증 정보와 쿼리가 없는 공개 HTTPS 주소를 지원합니다. SafeTensors(512MiB)는 SHA-256 지정 또는 Hugging Face의 공개 해시가 필요하고 PNG·JPEG·PDF(32MiB)는 SHA-256을 지정해야 합니다. UTF-8 TXT·MD·CSV·TSV·JSON·JSONL(8MiB)는 해시를 지정하지 않으면 형식 검사 후 해시만 기록합니다. 작업당 최대 8개입니다. 파일 검사로 안전성이 보장되지는 않으므로 출처와 사용 조건을 확인하세요.

**17.5 · Android 빌드** — Android 코드 작업에서 디버그 APK를 요청하세요. Homebrew Gradle 8과 OpenJDK 17이 필요하며 app 모듈의 compile SDK 35·36을 지원합니다. Google 패키지가 없으면 한 번 승인해 설치부터 빌드까지 진행합니다. 정해진 빌드 도구를 온라인으로 준비한 뒤 프로젝트는 별도 캐시로 오프라인에서 빌드하므로 추가 의존성이 있으면 실패할 수 있습니다. 전달 전 APK 서명을 확인하며 기기 실행은 별도입니다. 완료 판정에 요청한 파일 형식·이름·수량과 검증 실패 여부도 반영합니다.

**17.4 · 개발 도구** — 설정과 승인 후 설치 모두 Homebrew 파일을 최대 2GiB까지 재사용합니다. 공식 체크섬과 GitHub 빌드 증명은 매번 확인합니다. 최대 세 패키지를 동시에 검증하고 설치는 순서대로 진행합니다. 설치 파일은 처음 기록한 상태와 비교하므로 다른 설치 도구가 변경한 경우에도 중단될 수 있습니다. 인터넷 연결이 필요합니다.

**17.3 · 실시간 작업 연결망** — 어느 AI가 작업 중이고 누구와 메시지를 주고받는지 보여줍니다. 연결망을 확대하거나 대화 위 또는 배경에 표시하고, 필요 없을 때는 숨길 수 있습니다. 실행이 끝나면 연결망은 사라집니다.

**17.2 · 슬라이드를 화면으로 검토** — 완성된 PowerPoint 파일을 실행기가 그림으로 그리고, 검토 AI가 배치와 내용을 한 번에 확인합니다. Word와 Excel은 macOS가 그릴 수 있을 때 첫 화면을 확인합니다. 슬라이드 미리보기의 차트와 글꼴은 실제와 조금 다를 수 있습니다. Codex가 맡은 단계는 매번 전체 내용을 다시 보내지 않고 한 대화를 이어 갑니다.

검토가 필요한지는 작업을 맡은 AI가 자료를 읽고 판단합니다. 자료를 읽은 뒤 이 작업의 틀리기 쉬운 부분, 혼자 확인할 방법, 틀렸을 때의 영향, 자료의 충돌을 따집니다. 파일 형식이나 주제 단어로 정하지 않습니다. 자료가 분명하면 PPT와 엑셀도 AI 하나가 끝내고, 화면 배치만 한 번 확인합니다. 판단이나 자체 확인 기록이 없거나, 오류가 반복되거나, 외부 서비스를 변경하면 검토를 추가합니다. 작업 상세에서 판정과 이유를 볼 수 있습니다. 검토를 받으려면 요청에 "교차 검토"라고 적으세요. 검토 없이 해 달라고 하면 담당 AI가 결과를 스스로 확인할 수 있을 때 그대로 따르고, 위의 이유가 생기면 검토를 추가합니다. 프로젝트 코드 작업은 항상 검토합니다.

작업을 맡은 AI는 세부 작업을 다른 AI에게 맡기면서 필요한 내장 기능만 켤 수 있습니다. 웹 검색, 세부 에이전트, 작업 폴더 읽기 중에서 고르며 Claude와 Codex가 모두 지원합니다. 시작할 때 작업을 어떻게 나눌지도 판단합니다. 혼자 하거나, 나눠서 순서대로 하거나, 서로 기다릴 필요가 없는 부분을 최대 4개까지 동시에 맡깁니다. 나눌 만큼 크고 독립된 부분이 있을 때만 나누고, 결과는 담당 AI가 직접 합칩니다. 서로 맞춰야 하거나 상대의 오류를 잡아 줄 수 있는 부분이면 Claude, GPT, Gemini가 작업 도중에 직접 메시지를 주고받고, 연결망에도 AI끼리 이어진 선이 나타납니다. AI마다 최대 12개까지 보낼 수 있고 모든 메시지는 작업 기록에 남습니다. 이를 위해 처음 필요할 때 실행 Mac의 Antigravity 설정에 `lidrelay_peers` 항목 하나를 추가합니다. 다른 항목은 그대로 두며, 주고받는 작업이 아닐 때는 아무 도구도 제공하지 않습니다. 지우려면 `agy mcp remove lidrelay_peers`를 실행하세요. 세 AI가 모두 참여하면 독립 검토를 맡을 AI가 남지 않습니다. 담당 AI만 검토를 원했다면 서로 확인한 작업으로 끝내고 답변 아래에 그 사실을 적습니다. 검토를 직접 요청했거나, 외부 서비스를 바꿨거나, 오류가 반복됐거나, 파일을 만들었다면 검토 미완료로 표시합니다. 작업 상세에서 분배 방식과 이유를 볼 수 있습니다. 내장 검색은 권한 모드를 따릅니다. Claude는 작업 폴더만 읽습니다. Codex는 네트워크가 없는 읽기 전용 격리 환경에서 읽지만 이 Mac의 다른 파일도 읽을 수 있어, 같은 부분에 검색을 함께 켜지 않습니다. Codex 자체에 연결해 둔 앱, 플러그인, MCP 서버는 이런 승인과 기록을 거치지 않으므로 LidRelay 작업에서는 열지 않습니다. 명령 실행, 파일 수정, 외부 변경은 계속 LidRelay가 격리와 승인, 기록을 거쳐 실행합니다.

작업 현황은 LidRelay와 AI, 도구를 연결망으로 보여 줍니다. 실행기가 작업 중이라고 보고한 연결에만 빛이 흐릅니다. Codex와 Claude가 만든 세부 에이전트는 맡은 일과 상태를 함께 그 AI 위에 표시합니다. Antigravity는 세부 에이전트를 알려 주지 않습니다. 항목을 누르면 최근 단계를 볼 수 있습니다. 동작 줄이기를 켜면 움직임 없이 강조만 합니다.

**17.1 · 담당 AI 하나, 검토 한 번** — 한 AI가 코드 수정부터 실행과 측정까지 맡고, 다른 AI가 한 번 검토합니다. 작업의 첫 프로젝트 명령은 실행 전에 승인을 요청합니다. [작동 방식](docs/orchestration.md).

**17.0 · 실시간 웹** — 실행 Mac이 잠겨 있어도 작업 과정 패널에서 독립 브라우저를 볼 수 있습니다. [설정과 지원 범위](docs/tools.md). 실제 데스크톱을 제어할 때는 세션마다 해당 Mac에서 인증해야 합니다. 새 도우미 앱에 macOS 권한을 다시 허용해야 할 수 있습니다.

**컴퓨터 사용** — 채팅 첨부 메뉴나 메뉴 막대 아이콘 우클릭으로 여세요. 원격판은 로그인된 원격 Mac의 주 화면을 SSH로 전송합니다(H.264, 소리 제외). 원격 Mac에서 LidRelay Control의 화면 기록을 허용하고 다시 연결하세요. 손쉬운 사용을 허용한 뒤 제어 시작을 누르면 클릭, 세로 스크롤, 기본 키 입력이 가능합니다. 창을 닫으면 연결이 종료됩니다. 로컬판은 이 Mac의 손쉬운 사용을 이용합니다.

원격 Mac에 사용 가능한 화면이 있고 잠금이 풀려 있으면 Apple 화면 공유를 종료해도 됩니다. macOS가 잠기면 LidRelay가 잠금 해제를 기다리고 다시 연결되면 보기 전용으로 시작합니다. 호환되는 업데이트에서는 기존 제어 앱을 유지합니다. 제어 앱 자체가 교체되면 macOS가 권한을 다시 요청할 수 있습니다.

AI 추천을 요청하면 설정된 실행기를 통해 현재 모델 또는 프로필에 목표, 현재 창의 항목 이름, 최근 동작 이름을 보냅니다. 이름에 개인정보가 포함될 수 있습니다. 입력값과 화면 이미지는 보내지 않습니다. 한 번 또는 같은 창에서 최대 5회까지 추천받고, 매 동작은 직접 클릭해 실행합니다. 중지는 이미 끝난 동작을 되돌리지 않습니다. 대화의 AI별 활동 막대는 기록된 단계 순서이며 소요 시간이나 완료율을 나타내지 않습니다.

**16.3.0 예약과 비교** · 요청을 매일, 정한 요일, 일정한 간격 또는 한 번 자동으로 보냅니다. 매번 새 대화로 시작하거나 기존 대화에 이어가며, 승인은 항상 수동이고 AI 사용량이 듭니다. 실행 Mac이 켜져 있고 로그인되어 있어야 하며, 켜 둔 예약이 있는 동안 그 Mac에 백그라운드 항목을 등록합니다. 같은 요청에 대한 AI 두세 개의 답변을 나란히 비교하고 하나를 골라 계속할 수도 있습니다. 앱과 실행 Mac을 함께 업데이트하세요.

**16.2.1 실시간 웹 화면** · 페이지를 고치는 동안 이전 화면을 남겨 두고 이전 버전이라고 표시합니다. 뒤에 고친 버전도 작업당 12번까지, 전달하는 페이지는 따로 촬영합니다. 작업이 끝나도 마지막 화면이 남습니다. 일반 작업에서 웹 화면을 표시할 수 없으면 작업 현황에 이유를 표시합니다. 다시 시도한 작업이 또 실패하면 확인 필요에 다시 나타납니다.

**16.2.0 상태와 다음 행동** · 사이드바에서 진행 중, 확인 필요, 실패, 완료를 구분하고 확인할 작업만 모아 봅니다. 실행 중에는 현재 단계와 경과 시간을 표시합니다. 실패한 작업은 새 초안이나 다른 AI로 다시 시도할 수 있습니다. Antigravity에 보내는 요청은 더 이상 같은 Mac의 다른 사용자가 볼 수 있는 실행 인자로 전달하지 않습니다. 솔로 모드에 Claude Fable과 Codex 빠른 처리를 추가했습니다. 앱과 실행 Mac을 함께 업데이트하세요.

**16.1.0 신뢰성과 복구** · 검증에 실패한 결과를 성공으로 표시하던 여러 경우를 고쳤습니다. 실행기가 강제 종료되거나 네트워크가 끊겨도 상태를 바로잡고 이어서 진행합니다. 첨부한 프로젝트는 변경 내용을 합친 전체 ZIP으로 받을 수 있고, 제외한 파일은 이유와 함께 표시합니다. 웹 검사는 버튼, 입력, 탭, 스크롤을 실제로 조작해 확인합니다. 엑셀 수식은 계산한 값을 함께 저장합니다. 대화 내보내기, 요청 템플릿, 최근 30일 모델별 기록을 추가했습니다. 앱과 실행 Mac의 실행기를 함께 업데이트하세요. [변경 내역](docs/upgrade/UPGRADE_CHANGELOG.md)

**15.2.0 자동 분배** · 짧은 계산이나 자료 변환은 한 번의 응답에서 대조할 수 있습니다. 실행기는 명시된 출력 조건을 검사하고, 수정할 때 이전 검사 결과와 반례를 전달합니다. 다른 AI의 검토를 요청하면 검토를 유지합니다. 복구 가능한 답변 형식 오류는 추가 호출 없이 처리합니다. 작업 분배를 자동으로 설정하면 간단한 답변은 AI 하나가 맡습니다. 범위가 명확한 작업은 바로 작성하고 검토합니다. 복합 작업은 계획 단계에서 사용 가능한 AI와 프로필에 맞춰 역할을 나눕니다. 협업을 지정하려면 허용된 환경에서 /team을 사용하세요. Eco의 추가 분석 한도와 솔로 설정은 유지됩니다. 앱과 실행 Mac의 실행기를 함께 업데이트하세요.

**14.0.0 제작 및 검토** · 이미지 분석 시간이 초과되면 참여 가능한 AI에 이미지를 포함해 한 번 더 맡길 수 있습니다. 이때 사용량이 추가로 듭니다. 수정한 결과물이 실행 검사를 통과한 뒤 독립 검토에서 새 문제가 발견되면 단계별 작업의 기본 한도에 한해 한 번 더 수정하고 검증합니다. 같은 문제가 반복되거나 지정한 목표 한도에 도달하거나 사용자 결정이 필요한 경우에는 멈춥니다. 결과 파일을 확인하고 직접 쓰기로 한 부분을 작성하세요.

**실시간 작업창** · 채팅에서 진행 중인 단계를 누르면 담당 AI와 작성된 문단·슬라이드·시트, 파일 변경 요약, 검사 이미지가 있는 경우 해당 화면을 볼 수 있습니다. 화살표로 이전 항목을 읽거나 변경 전 내용을 비교하고, 수정 요청은 채팅창에 입력하세요. 완성된 PPTX는 네트워크를 차단한 LibreOffice로 변환해 표시하며 변환할 수 없으면 훑어보기를 사용합니다. 새 PPT는 슬라이드 배치를, PDF와 Word는 작성 중인 구간을 PDF로 조판한 마지막 면을 표시합니다. 시트는 첫 6열의 제목과 최근 최대 11행을 수식 계산 없이 표시합니다. 텍스트와 Markdown은 일부 내용을, 지원하는 코드 파일은 저장 후 변경 구간을 최대 5줄까지 표시합니다. 실행기의 문서 환경과 모델의 중간 출력에 따라 표시 시점과 범위가 달라집니다. 진행본은 임시 표시되며 미리보기 자체에는 AI 사용량이 들지 않습니다. 여러 AI가 분담한 결과와 검산 방법을 제작과 검토에 활용합니다. 자율 실행에서는 파일을 쓴 뒤 파일 정보와 일부 텍스트를 표시합니다. 브라우저 검사를 켜면 단일 HTML을 최대 세 번 오프라인으로 렌더링합니다. 화면 검사와 버튼 동작 검사는 별개입니다. 앱과 실행기를 함께 업데이트하세요.

**11.0.0** · 작업 종류별로 작성·수정·검토 기준을 적용하고 중단된 문서 작업에서도 검사한 작업본을 열 수 있습니다. 발표 자료에 출처가 있는 사진, 편집 가능한 표, 발표자 노트를 넣을 수 있습니다. 배치 미리보기는 최대 16장의 근사 화면이므로 최종 표시는 사용하는 앱에서 확인하세요. 실행기도 함께 업데이트하세요.

**10.0.3** · 문서 생성 후 결과 전달과 미리보기가 중단되는 문제를 수정했습니다. 실행 Mac에서 실행기를 업데이트한 뒤 실패한 작업을 이어서 진행하세요. 원격판에서 **터미널에서 인증**을 누르고 **이 Mac의 키체인에 저장**을 선택하면 재시동 후에도 키체인으로 다시 연결합니다. 선택을 해제하면 SSH 에이전트에 1시간만 등록합니다. 로컬판은 SSH를 사용하지 않습니다.

**10.0.2** · 대화 삭제 시 초안을 새 작업으로 옮기거나 함께 삭제할 수 있습니다. 원격판에서 SSH 인증이 거부되면 **터미널에서 인증**을 누르세요. 인증이 끝나면 연결을 다시 확인합니다. 전송 직후 대화 열기, 최신 파일의 저장 상태 표시, 일부 모델만 지원할 때의 솔로 선택도 수정했습니다.

**10.0.1** · CLI 수동·자동 업데이트 오류를 수정했습니다. 작업을 실행하는 Mac에서 실행기를 먼저 업데이트한 뒤, 이전에 실패한 항목은 설정 → 개발 환경에서 업데이트를 다시 누르세요.

**10.0.0** · 자료 검색, 협업 토큰 예산, 문서 검사, 웹 검색, 선택 편집, 수정안 격리 검사, 별도 질문, 캡처·받아쓰기와 답변 평가를 통합했습니다. [사용법과 범위](docs/roadmap.md)

**9.0.0** · 부분 편집과 오프라인 HTML 미리보기, `/research` 웹 출처 대조, 프로젝트 자료 검색, 병렬 구현안 비교, 파일별 되돌리기와 이미지 검토 배분을 통합했습니다. [사용법과 범위](docs/roadmap.md)

**8.5.0** · 솔로에서 짧은 질문의 지침과 중복된 실행 기록을 줄였습니다. 작업 상세에서 단계별 토큰을 확인하고 목표 모드에서 예산을 설정하세요. 보고된 입출력과 캐시를 합산해 다음 단계 전에 멈춥니다. 별도 호출과 미보고 사용량은 제외되며 한 단계에서 예산을 넘을 수 있습니다.

**8.6.0** · Codex에 이어 Claude와 Antigravity 솔로에서도 이미지를 읽습니다. 작업 상세에서 이미지별 관찰 기록을 확인하세요. 기록은 모델이 해당 이미지를 언급했다는 뜻입니다. Claude는 이미지 블록, Antigravity는 격리된 임시 복사본과 읽기 완료 기록을 사용합니다. 두 경로는 호출당 이미지 18 MiB까지 처리합니다.

**8.4.0** · 입력창의 모델 메뉴에서 대화별로 **오케스트레이터**와 **솔로**를 전환하거나 **설정 → AI 및 모델**에서 새 작업 기본값을 바꿀 수 있습니다. GPT(Codex), Gemini(Antigravity), Claude(Claude Code) 중 하나를 고른 뒤 모델과 지원되는 추론 강도를 선택하세요. 선택한 AI만 작업을 받으며 다른 AI로 자동 전환하거나 독립 검토를 요청하지 않습니다. 실행 Mac에서 CLI에 로그인한 뒤 목록을 새로고침하세요. 솔로 모드와 변경 알림을 쓰려면 실행기도 함께 업데이트하세요.

**8.3.0** · Claude Code, Codex, Antigravity의 답변을 작성 중에 볼 수 있습니다. 작업 분배와 권한 처리를 Rust로 옮겼습니다.

**7.x에서 업데이트할 때** · 진행 중인 작업이 끝나면 실행 Mac에 안정 버전 Rust를 설치하고 같은 버전 소스에서 `bash setup.sh local` 또는 `bash setup.sh remote`를 먼저 실행하세요. 앱 자동 업데이트는 클라이언트만 교체합니다. 기존 프로젝트와 로그인, 모델 설정은 유지됩니다.

작업 중지·재개, 인용문 조회, 사본 편집, 병렬 코드 제안, 브라우저 재생, 인터랙티브 HTML, 프로젝트 디자인을 추가했습니다. 실행 Mac에도 같은 버전의 실행기가 필요합니다. [변경 내용과 지원 범위](docs/roadmap.md)

**7.6.3** · 보조 AI의 작업량, 모델, 입력 크기에 따라 제한 시간을 조절하고 새 출력이 있으면 상한 내에서 연장합니다. 대체 가능한 분석은 한 번 재배정합니다. 이 버전의 소스에서 로컬판은 이 Mac에서 `bash setup.sh local`, 원격판은 원격 Mac에서 `bash setup.sh remote`를 실행해 실행기도 업데이트하세요.

**7.6.2** · 메뉴 막대 목록에서 대기와 실행 상태를 같은 속도로 회전하는 링으로 구분합니다. 대화창에서도 대기 상태를 확인할 수 있습니다.

**7.6.1** · 로컬판과 원격판의 개발 도구 목록 표시 오류를 수정하고 설정 화면을 정리했습니다.

**7.6.0** · 자율 실행이나 개발 작업에 필수 도구가 없으면 AI가 설치 승인을 요청할 수 있습니다. 대화에서 대상 Mac과 패키지를 확인하고 ‘설치 후 계속’을 누르세요. Turbo에서도 승인이 필요합니다. 공식 Homebrew 바이너리와 의존성의 SHA-256 및 GitHub 빌드 증명을 확인한 뒤 설치합니다. 성공하면 같은 작업을 이어갑니다. 검증 실패 시 다시 승인을 받습니다. 설정에서도 동일하게 검증하며 다른 설치 패키지가 의존하는 도구의 업데이트는 차단합니다. 실행 Mac에서 [GitHub CLI](https://cli.github.com/)를 별도로 설치한 뒤 `gh auth login`과 `gh auth status`로 로그인을 확인하세요. 외부 저장소, 소스 빌드, Cask는 제외됩니다. SDK와 시뮬레이터 설정이나 격리 환경 호환성은 별도입니다. 실행기도 업데이트하세요.

**7.4.1** · 빈 파일과 읽을 수 없는 항목은 작업 상세 → 첨부 처리 내역에서 확인할 수 있습니다. 읽을 수 있는 자료로 작업을 계속합니다. 민감정보와 보호된 경로, 위험한 압축 파일은 여전히 전송이 차단될 수 있습니다.

**7.4** · 첨부 검토 중 앞서 확인한 이미지와 계산 근거를 다음 단계에서도 참조합니다. PowerPoint 발표자 노트도 선택한 AI 제공자에게 전달될 수 있습니다. 앱과 같은 버전의 소스에서 로컬판은 이 Mac에서 `bash setup.sh local`, 원격판은 SSH 호스트에서 `bash setup.sh remote`를 실행하세요. **설정 → AI 및 모델 → 작업 분배**에서 전체 또는 프로젝트별로 협업 방식을 선택할 수 있습니다.

[작업실 안내 · 목표, 토론, 검색, 분기, 업데이트](docs/workspace.md#한국어)

[실행 계획 검토와 플랫폼별 테스트](docs/verification.md#한국어)

[스킬, AI 협업, 브라우저 검사 및 MCP 설정](docs/tools.md#한국어)

**Claude Code, Codex, Antigravity가 한 작업을 이어서 처리합니다.** 프로젝트에 자료와 요청을 한 번 올리면 각 단계가 앞 단계의 결과를 이어받습니다. 진행 상황과 승인 요청, 최종 결과를 같은 창에서 확인하세요.

| 단계 | 담당 AI 예시 | 역할 |
| --- | --- | --- |
| 계획 | Claude Code | 요구사항을 읽고 해결 방향 제안 |
| 구현 | Codex | 계획에 따라 결과물 작성 |
| 독립 검토 | Antigravity | 구현 결과를 점검하고 문제 제시 |
| 최종 판단 | Claude Code | 검토 결과를 바탕으로 추가 수정 여부 판단 |

**설정 → AI 및 모델**에서 Eco·Balance·Deep별로 제공자의 기본 모델과 추론 강도를 선택하세요. 세 프로필 모두 간단한 작업에는 가벼운 모델을 사용할 수 있습니다. 이전 검토 설정은 해당 제공자의 기본값을 변경할 때까지 유지합니다. 코드 작성자는 독립 검토에서 제외됩니다.

[단계별 모델 설정](docs/usage.md#단계별-모델-설정) · [사용량 연동](docs/usage.md#사용량-연동) · [설치 문제 해결](docs/usage.md#문제가-생기면)

**17.6 · Android 앱 미리보기**

사이드창에서 신뢰할 수 있는 APK(최대 32MiB)를 열고 **에뮬레이터에서 실행**을 누르세요. 화면을 클릭하거나 드래그하고 스크롤할 수 있습니다. 아래 버튼으로 뒤로 가기, 홈, 최근 앱, 앱 다시 열기를 사용할 수 있습니다. 에뮬레이터를 종료하거나 패널을 닫으면 임시 기기와 데이터가 삭제됩니다. 기기 네트워크는 기본적으로 꺼져 있습니다.

실행할 Mac에 Android Emulator, Android SDK Platform-Tools, 기본 또는 Google APIs ARM64 시스템 이미지(API 30 이상, 정식 숫자 버전)가 필요합니다. SDK는 `~/.local/share/lidrelay-preview/sdk`, `~/Library/Android/sdk` 순서로 찾습니다. 원격판에서는 원격 Mac에 설치하세요. 화면과 입력은 SSH로 전송합니다.

### 맥북을 덮어도 집에 있는 Mac에서 계속 실행

**원격판**에서는 맥북으로 파일과 요청을 보내고 작업 ID가 뜨면 덮개를 닫고 이동할 수 있습니다. 집에 있는 맥미니가 깨어 있는 동안 작업을 이어갑니다. 다시 연결해 진행 상황을 확인하고 결과물을 내려받으세요. 승인이 필요한 단계에서는 사용자의 결정을 기다립니다.

**로컬판**은 Mac 한 대에서 같은 파이프라인을 실행합니다. 작업 중에는 해당 Mac을 깨어 있게 유지하세요. 앱 화면은 현재 한국어입니다.

| | [LidRelay Local](docs/local.md) | [LidRelay](docs/remote.md) |
| --- | --- | --- |
| 이런 경우에 | Mac 한 대에서 바로 작업 | 맥북을 덮어도 다른 Mac에서 작업 계속 |
| 실행기와 AI 로그인 | 현재 Mac | 작업을 맡을 Mac |
| 연결 | SSH 불필요 | SSH 키와 호스트 별칭 |
| 작업 기록 | 현재 Mac에 저장 | 실행 Mac에 저장 |
| 첫 설치 | [로컬 가이드](docs/local.md) | [원격 가이드](docs/remote.md) |

두 앱을 함께 설치할 수 있습니다. 로컬판도 AI 서비스를 이용할 때 인터넷을 사용합니다.

## 할 수 있는 일

- 프로젝트별로 대화를 이어 가고 자료를 첨부합니다. 파일 붙여넣기와 드래그를 지원합니다.
- 코드 변경안을 검토하고 문서, 슬라이드, 스프레드시트를 만듭니다. 결과 파일을 클릭해 미리 보고 다운로드 버튼으로 사본을 저장합니다.
- 작업 단계, 승인 요청, 독립 검토 결과와 제공자가 공개하는 잔여 사용량을 확인합니다.
- 메뉴 막대에서 서비스별 잔여율을 보거나 로고와 실행 건수만 표시합니다.

## 빠른 시작

Apple Silicon Mac과 macOS 14 이상을 대상으로 합니다. 소스에서 빌드하며 별도의 서명된 설치 패키지는 제공하지 않습니다. Xcode Command Line Tools, Rust 컴파일러와 Cargo, 실행 Mac의 Python 3.12와 로그인된 지원 CLI를 준비하세요. [준비 방법](docs/local.md)

아래는 한 대에서 사용하는 경우입니다. 원격으로 사용하려면 [두 Mac에 나눠 설치하기](docs/remote.md)로 이동하세요.

```sh
git clone https://github.com/QuietJ00/LidRelay.git
cd LidRelay
PYTHON=python3.12 bash setup.sh local
bash build.sh local --install
open "$HOME/Applications/LidRelay Local.app"
```

메뉴 막대에서 LidRelay를 열고 **프로젝트 열기 → 새 작업**을 선택합니다. 처음에는 수동 승인과 Balance로 시작하세요. 예를 들어 “첨부한 회의록에서 결정 사항과 담당자를 표로 정리하고 Markdown으로 저장해 줘”라고 입력하고 파일을 붙여넣습니다.

## 데이터와 권한

요청과 파일 내용은 작업에 참여하는 AI 제공자에게 전송될 수 있습니다. 사용량 표시를 끄더라도 해당 제공자의 작업 실행은 차단되지 않습니다. 민감한 자료를 넣기 전에 [권한과 저장 위치](docs/usage.md)를 확인하세요. 외부 요청은 수동 승인이 기본입니다. Turbo를 사용하면 계정 권한으로 외부 변경이 자동 실행될 수 있습니다.

LidRelay는 독립적인 무료 오픈소스 프로젝트입니다. AI 구독 및 사용료는 각 사용자에게 적용됩니다. 소스에 [MIT 라이선스](LICENSE)가 적용되며 [외부 구성요소](THIRD_PARTY_NOTICES.md)와 [상표 및 아이콘](BRANDING.md)에는 별도 조건이 있습니다. 새 설치의 기본 표시는 macOS 시스템 기호입니다.

[설치 및 실행 문제](docs/usage.md) · [보안 제보](SECURITY.md) · [소스 검증](docs/usage.md#검증과-배포)
