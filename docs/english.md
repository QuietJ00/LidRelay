# LidRelay on macOS

[Overview](../README.md) · [Third-party notices](../THIRD_PARTY_NOTICES.md) · [Security](../SECURITY.md)

LidRelay puts AI tasks, files and usage meters in a Mac menu bar app. Choose **Local** for a single Mac or **Remote** to keep accepted tasks running on a second, awake Mac when your laptop sleeps. The interface is currently in Korean. Local execution still sends requests and relevant files to the AI providers.

## Requirements

Use Apple Silicon and macOS 14 or later. Install Xcode Command Line Tools with `xcode-select --install` if needed. On the Mac that will run jobs, install Python 3.12, check `/usr/bin/ruby --version` and sign in to at least one supported CLI as the user running LidRelay. See [Claude Code](https://code.claude.com/docs/en/overview), [Codex](https://developers.openai.com/codex/cli/) or [Antigravity](https://antigravity.google/docs/cli). Use `brew install python@3.12 tmux` if you use Homebrew. tmux is needed for Claude usage. GitHub actions require a separate `gh auth login` on the execution host.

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
ssh -o BatchMode=yes -o StrictHostKeyChecking=yes studio '/usr/bin/ruby ~/.local/share/lidrelay/menu-status.rb jobs'
bash build.sh remote --install
open "$HOME/Applications/LidRelay.app"
```

The remote runner lives in `~/.local/share/lidrelay`. Results go to `~/LidRelay-Results` on the execution Mac. Confirm a job ID before closing your laptop. Reconnect to refresh results.

## First task and troubleshooting

Right-click the menu bar icon, choose **프로젝트 열기** (Open projects), press ⌘N and enter a request. Attach files by pasting or dropping them. Click the file name to preview it or the download button to save a copy. Choose **수동** (manual approval) for your first task. Turbo can automatically perform external writes. Treat untrusted files and generated code with care.

- On the execution Mac, run `~/.local/bin/lidrelay-local quota --setup-claude` for Local or `~/.local/bin/lidrelay quota --setup-claude` for Remote. Review the dedicated empty usage directory before trusting it. Unavailable metrics are not estimates.
- If a CLI cannot be found, check `~/.local/bin`, `/opt/homebrew/bin` and `/usr/local/bin`. Hiding a service from the menu does not prevent routing to it. Multiple providers may receive your input.
- Use the gear menu and **모델 설정** to configure models by profile and stage. The default model comes from each CLI. Independent review needs a provider that did not author the change.
- To update, finish active jobs, run `git pull --ff-only` on each Mac and repeat its setup or build command. Keep your runner directory and its `models.json`. Do not publish logs, request files or account credentials.
- Run `bash check.sh` to test both builds without installing them. This project is distributed as source. Local builds are ad-hoc signed and not notarized by Apple.
