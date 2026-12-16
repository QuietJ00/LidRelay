# LidRelay on macOS

[Overview](../README.md) · [Third-party notices](../THIRD_PARTY_NOTICES.md) · [Security](../SECURITY.md)

LidRelay puts AI tasks, files and usage meters in a Mac menu bar app. Choose **Local** for a single Mac or **Remote** to keep accepted tasks running on a second, awake Mac when your laptop sleeps. The interface is currently in Korean. Local execution still sends requests and relevant files to the AI providers.

## Requirements

Use Apple Silicon and macOS 14 or later. Install Xcode Command Line Tools with `xcode-select --install` if needed. On the Mac that will run jobs, install Python 3.12, install the stable Rust toolchain (Cargo and rustc) and sign in to at least one supported CLI as the user running LidRelay. See [Claude Code](https://code.claude.com/docs/en/overview), [Codex](https://developers.openai.com/codex/cli/) or [Antigravity](https://antigravity.google/docs/cli). Use `brew install rust python@3.12 tmux` if you use Homebrew. tmux is needed for Claude usage. GitHub actions require a separate `gh auth login` on the execution host.

Clone the repository on each Mac involved. Use matching versions.

```sh
git clone https://github.com/QuietJ00/LidRelay.git
cd LidRelay
```

## Local

```sh
PYTHON=python3.12 bash setup.sh local
~/.local/bin/lidrelay-local models
bash build.sh local --install
open "$HOME/Applications/LidRelay Local.app"
```

The runner lives in `~/.local/share/lidrelay-local`. Results go to `~/LidRelay-Local-Results`. Sleeping the Mac can interrupt a job.

## Remote

On the **execution Mac**, enable Remote Login for the intended user only. Use a trusted LAN or VPN. Install the runner in the cloned repository.

```sh
PYTHON=python3.12 bash setup.sh remote
~/.local/bin/lidrelay list
```

On the **client Mac**, use an existing SSH alias or create a dedicated key with `ssh-keygen -t ed25519 -f ~/.ssh/id_ed25519_lidrelay`. Append only its public key to the remote user's `~/.ssh/authorized_keys`. Add a block to the client's `~/.ssh/config` with your actual host name and user.

```sshconfig
Host studio
    HostName studio.local
    User example
    IdentityFile ~/.ssh/id_ed25519_lidrelay
    IdentitiesOnly yes
```

Check the host key fingerprint against the execution Mac before accepting. The batch command must print JSON without prompting for a password. Then install the client and enter `studio` on first launch.

```sh
ssh-add ~/.ssh/id_ed25519_lidrelay
ssh studio 'whoami'
ssh -o BatchMode=yes -o StrictHostKeyChecking=yes studio '~/.local/share/lidrelay/lidrelay-runner menu jobs'
bash build.sh remote --install
open "$HOME/Applications/LidRelay.app"
```

The remote runner lives in `~/.local/share/lidrelay`. Results go to `~/LidRelay-Results` on the execution Mac. Confirm a job ID before closing your laptop. Reconnect to refresh results.

### SSH reconnection

When authentication is needed, select **Authenticate in Terminal**. **Save passphrase in Keychain** is selected by default. Enter the passphrase in Terminal. Apple's SSH client uses the configured private key file and verifies a fresh connection with the agent disabled. The app remembers only the choice for that host alias. It does not edit SSH configuration or store passphrases. macOS may store the passphrase when it unlocks the key, even if the server later refuses access. The login keychain must be unlocked. A changed key or a locked keychain can require authentication again.

Clear the checkbox to use the SSH agent for one hour instead. This does not remove an existing Keychain entry. For hardware tokens and agent-only accounts, use your normal agent. Existing SSH settings apply until a successful choice. A host key warning requires separate fingerprint verification.

## First task

Right-click the menu bar icon, choose **프로젝트 열기** (Open projects) and press ⌘N. Paste or drop a file, choose Balance and **수동** (Manual), then try “Summarize these notes in a Markdown table with a decision, owner and deadline for each item.” Click a result name to preview it or the download button to save a copy.

For a terminal preview, run these commands on the execution Mac. For Remote use `runner="$HOME/.local/bin/lidrelay"`. Remove `--preview` to submit a real request, which can consume quota.

```sh
runner="$HOME/.local/bin/lidrelay-local"
"$runner" "Draft a three-item agenda" --format md --profile balanced --preview
"$runner" list
```

## Pipeline settings

1. Open **Settings → AI & Models**. Choose task allocation globally or by project. Auto lets AI decide whether to delegate. Direct request requires `/team`. Off skips extra analysis.
2. Model choices apply across projects by profile. Eco skips specialist analysis. Balance can use one specialist and Deep can use two in parallel.
3. Select the base model and effort for each provider. All profiles may use lighter models within the provider for simple tasks. The planner assigns workload levels to the lead and individual specialists.
4. The runner can return to base settings for invalid responses or requests for deeper reasoning. Reviews retain previous overrides until you edit that provider. CLI default leaves model selection to the CLI.
5. Click **저장** (Save). New jobs use these choices. Run `"$runner" models` to inspect them. If another client changed the settings, use **다시 불러오기** (Reload) before editing again.

The execution Mac queries Codex through `model/list` and Antigravity through `agy models`. Claude Code offers aliases and saved names. Account access can vary. If discovery fails, you can still choose CLI defaults and saved models. For Antigravity models with an effort suffix, selecting the model also sets its effort.

For example, you can put Codex in charge of planning and Claude Code in charge of implementation. A preference does not force an ineligible provider to run. Independent review excludes providers that wrote code. If none qualify, review stays incomplete. Some tasks require a specific CLI for images or use the implementation settings for direct tool calls.

The runner stores [models.json](../models.example.json) on the execution Mac. Within a profile, the optional `providers` array follows the four stages above. Each provider accepts one model/effort pair for all stages or four legacy pairs with the second pair used as the base for new runs. Existing files without `providers` keep automatic routing. This example changes Balance only.

```json
{"balanced":{"providers":["CODEX","CLAUDE","ANTIGRAVITY","AUTO"],"CODEX":["default","medium"]}}
```

## Usage meters

Sign in with each CLI on the Mac running the jobs, under the same user as the runner. No separate token needs to be copied into LidRelay.

| Service | How to connect |
| --- | --- |
| Codex | Automatic after login if the CLI app server supports `account/rateLimits/read` |
| Antigravity | Automatic after login if `agy usage --json` returns usage data |
| Claude Code | Install tmux and complete the one-time folder trust check below if usage is missing |

Run on the execution Mac with the appropriate runner from the previous section.

```sh
brew install tmux
"$runner" quota --setup-claude
```

Inspect the dedicated `usage-room` inside your runner directory before trusting it. Exit Claude Code and run `"$runner" quota`. In the project window press **⌘U** to see remaining quota and reset times. The menu bar gear → **사용량 표시** controls visibility only. Usage refreshes every five minutes and jobs every minute. Missing values mean unavailable data, never an estimate of zero. Check the remote connection, account login and CLI version if values are missing.

## Privacy and approvals

Requests and files may go to multiple providers, including fallbacks. Local still uses online AI services. The execution Mac stores job history, logs and attachment copies. Manual approval prompts for external tool requests. Auto permits eligible reads of specified HTTPS addresses and GitHub repositories. Turbo can also authorize writes, including creating repositories. Review permissions before using it.

## Updates and troubleshooting

- Finish active jobs. Run `git pull --ff-only` on each Mac. Repeat the matching setup command on the execution Mac first, then the build and install command on the client. Local uses one Mac for both. Keep the runner directory and its `models.json`.
- If a CLI is missing, check `~/.local/bin`, `/opt/homebrew/bin` and `/usr/local/bin`. For SSH issues, repeat the batch check above. Check the job list before resubmitting.
- Run `bash check.sh` to test both builds without installing them. Builds are ad-hoc signed and are not notarized by Apple.

### Store original files

Open the project menu → Instructions and shared files → Shared files. Turn off automatic attachment for new files, select the originals and save. Stored originals are excluded from future AI requests. Up to 512 visuals can be indexed. Batch size depends on provider and image bytes. Additional batches contain up to 24 visuals. This uses additional calls and depends on availability and budget. Each project can store 128 files totaling 512 MiB. A request accepts 64 direct attachments totaling 512 MiB, with up to 512 analysis images or rendered pages within a shared 31 MiB encoded-image budget. When a document exceeds the visual budget, its text and a count of omitted visuals are still included.

### CLI updates

Open Settings → Developer tools to check Claude Code, Codex CLI and Antigravity. Update appears only for a newer confirmed release. The execution Mac checks release metadata on app launch and every six hours with a six-hour cache. Refresh bypasses the cache.

Auto-update CLIs defaults to off. Enabling it for the account on the execution Mac schedules updates during periodic checks and waits for active LidRelay jobs to finish. Only native standalone installations in supported locations qualify. Use the original package manager for Homebrew or npm. Opening AI & Models refreshes available models without changing saved choices.

### 6.0 candidate selection

Send tasks normally. The activity list shows alternative generation, blind comparison and the reason for selection when used. Eco skips the extra comparison. Balance considers first-turn questions of at least 320 characters. Deep considers questions of at least 80 characters or analysis, comparison and evaluation requests. This path can add two model calls. It requires three available providers and available budget. Attachments, follow-ups, slash commands and external actions are excluded. Local calculations may supply evidence. A tie or failure keeps the first answer for review.

For document and code revisions, the runner can retain a previously checked candidate based on platform checks, independent review and outstanding defects. Check the indicated revision and review status. Passing automated checks does not guarantee factual or visual accuracy.

### 6.1 visual review

The activity list shows how many rendered samples were inspected and how many corrections were requested. Autonomous jobs render every PDF page for blank detection and send up to eight PDF/image samples to Codex. Revised PDFs prioritize previously flagged page numbers, which may shift after reflow. Sampling cannot certify every page.

The standard renderer uses first/middle/last PDF samples and supported Office first-screen previews. Web and app checks use available isolated screenshots. Autonomous Office checks cover structure and text, without certifying unseen layouts. Visual inspection uses an additional call per round when a suitable model is available. The visual observer cannot independently approve its own work. No new settings are required.
