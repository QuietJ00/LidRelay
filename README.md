<p align="center"><img src="docs/icon.png" width="88" alt=""></p>
<h1 align="center">LidRelay</h1>
<p align="center">One macOS workspace for AI tasks on this Mac or a second Mac over SSH.</p>
<p align="center"><a href="docs/english.md">English setup</a> · <a href="docs/local.md">로컬 설치</a> · <a href="docs/remote.md">원격 설치</a> · <a href="docs/usage.md">사용법과 문제 해결</a></p>

맥북에서 작업을 맡기고, 이동한 뒤 같은 프로젝트에서 결과를 확인하세요. LidRelay는 Claude Code, Codex, Antigravity CLI로 실행한 작업을 macOS 메뉴 막대와 프로젝트 창에 모아 보여 줍니다. 현재 앱 인터페이스는 한국어입니다.

| | [LidRelay Local](docs/local.md) | [LidRelay](docs/remote.md) |
| --- | --- | --- |
| 이런 경우에 | Mac 한 대에서 바로 작업 | 맥북을 덮어도 다른 Mac에서 작업 계속 |
| 실행기와 AI 로그인 | 현재 Mac | 작업을 맡을 Mac |
| 연결 | SSH 불필요 | SSH 키와 호스트 별칭 |
| 작업 기록 | 현재 Mac에 저장 | 실행 Mac에 저장 |
| 첫 설치 | [로컬 가이드](docs/local.md) | [원격 가이드](docs/remote.md) |

두 앱을 함께 설치할 수 있습니다. 로컬판도 AI 서비스를 이용할 때 인터넷을 사용합니다. 원격판은 **실행 Mac에 접수된 작업**을 그 Mac이 깨어 있는 동안 계속 실행합니다. 상태 조회와 결과 다운로드에는 재연결이 필요합니다.

## 할 수 있는 일

- 프로젝트별로 대화를 이어 가고 자료를 첨부합니다. 파일 붙여넣기와 드래그를 지원합니다.
- 코드 변경안을 검토하고 문서, 슬라이드, 스프레드시트를 만듭니다. 결과 파일을 클릭해 미리 보고 다운로드 버튼으로 사본을 저장합니다.
- 작업 단계, 승인 요청, 독립 검토 결과와 제공자가 공개하는 잔여 사용량을 확인합니다.
- 메뉴 막대에서 서비스별 잔여율을 보거나 로고와 실행 건수만 표시합니다.

## 빠른 시작

Apple Silicon Mac과 macOS 14 이상을 대상으로 합니다. 소스에서 빌드하며 별도의 서명된 설치 패키지는 제공하지 않습니다. Xcode Command Line Tools, 시스템 Ruby, 실행 Mac의 Python 3.12와 로그인된 지원 CLI를 준비하세요. [준비 방법](docs/local.md)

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
