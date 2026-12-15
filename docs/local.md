# 한 대에서 사용하기

[처음으로](../README.md) · [원격 설치](remote.md) · [사용법](usage.md)

## 1. 실행할 Mac 준비

Apple Silicon과 macOS 14 이상을 권장합니다. 앱 빌드에는 Swift 컴파일러가, 실행기에는 Rust 컴파일러와 Cargo, Python이 필요합니다. Homebrew를 쓴다면 `brew install rust`로 준비할 수 있습니다. 터미널에서 다음을 확인합니다.

```sh
uname -m
sw_vers -productVersion
xcode-select -p
swiftc --version
cargo --version
python3.12 --version
```

Command Line Tools가 없으면 `xcode-select --install`을 실행하고 설치 창의 절차를 마칩니다. Python 3.12는 [Python 공식 배포판](https://www.python.org/downloads/macos/)이나 [Homebrew](https://brew.sh/)로 설치할 수 있습니다. Homebrew를 쓴다면 아래 두 패키지로 Python과 Claude 사용량 조회용 tmux를 준비할 수 있습니다.

```sh
brew install python@3.12 tmux
```

## 2. AI 서비스 연결

사용할 CLI를 하나 이상 설치하고 **작업을 실행할 계정**으로 터미널에서 직접 로그인합니다. 독립 검토를 받으려면 작성에 참여하지 않은 다른 제공자가 필요합니다. 여러 제공자를 설치하면 작업 단계와 한도에 따라 다른 CLI가 호출될 수 있습니다.

| 설치 안내 | 터미널에서 실행 | 설치 확인 |
| --- | --- | --- |
| [Claude Code](https://code.claude.com/docs/en/overview) | `claude` | `claude --version` |
| [Codex](https://developers.openai.com/codex/cli/) | `codex` | `codex --version` |
| [Antigravity](https://antigravity.google/docs/cli) | `agy` | `agy --version` |

CLI에 표시되는 로그인 절차를 따릅니다. GitHub 계정으로 작업할 때만 실행 Mac에서 [GitHub CLI](https://cli.github.com/)를 설치하고 `gh auth login`을 진행합니다. 토큰이나 키를 프로젝트 파일에 넣지 마세요.

## 3. 설치와 확인

이미 소스를 내려받았다면 해당 폴더에서 세 번째 줄부터 실행합니다.

```sh
git clone https://github.com/QuietJ00/LidRelay.git
cd LidRelay
PYTHON=python3.12 bash setup.sh local
~/.local/bin/lidrelay-local models
~/.local/bin/lidrelay-local list
bash build.sh local --install
open "$HOME/Applications/LidRelay Local.app"
```

설치 스크립트는 사용자 전용 가상 환경에 [문서 처리 패키지](../requirements.txt)를 설치합니다. Python을 다른 위치에 설치했다면 `PYTHON`에 해당 실행 파일의 전체 경로를 지정합니다. 처음에는 작업 목록이 비어 있어도 정상입니다.

## 4. 첫 작업

메뉴 막대 아이콘을 우클릭해 **프로젝트 열기**를 선택하고 ⌘N을 누릅니다. “할 일 세 가지를 체크리스트로 만들어 Markdown 파일로 저장해 줘”처럼 작은 요청으로 시작하세요. 실제 제출에는 AI 사용량이 소모됩니다.

Claude 한도가 비어 있으면 아래 명령으로 전용 폴더를 확인합니다. 표시된 위치가 본인의 `~/.local/share/lidrelay-local/usage-room`인지 확인하고 신뢰할 수 있을 때만 승인하세요. 사용량이 보이면 종료한 뒤 앱에서 새로고침합니다.

```sh
~/.local/bin/lidrelay-local quota --setup-claude
~/.local/bin/lidrelay-local quota
```

맥북이 잠들면 작업이 일시 중지되거나 연결이 끊길 수 있습니다. 덮개를 닫은 뒤에도 실행하려면 [원격판](remote.md)을 사용하세요.

[단계별 AI와 모델 설정](usage.md#단계별-모델-설정) · [서비스별 사용량 연동](usage.md#사용량-연동)
