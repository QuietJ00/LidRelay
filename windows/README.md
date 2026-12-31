# LidRelay Local for Windows · 0.2 preview

This is a Windows x64 desktop port in progress. It runs AI command-line clients on this PC, without SSH or a Mac. Prompts, recent history and selected attachment content are sent to the selected services. Local execution still requires network access and personal CLI logins. No credentials are distributed.

## 실행

1. 압축을 풀고 LidRelay.Local.exe를 실행합니다. .NET 런타임은 포함됩니다. 코드 서명 전 시험판입니다.
2. 첫 화면 또는 설정에서 Codex CLI, Claude Code, Antigravity CLI(agy) 중 하나의 **설치**를 누릅니다. 출처를 확인하고 승인하면 PowerShell에서 설치 후 다시 검색합니다. 새 터미널에서 각각 `codex`, `claude`, `agy`를 실행해 로그인하세요. WSL에만 설치된 도구는 표시되지 않습니다. 설치 스크립트의 SHA-256이 변경되면 설치가 차단되므로 최신 LidRelay를 확인하세요.
3. 솔로는 한 AI에 요청합니다. 협업은 작성자와 검토자를 직접 선택합니다. 오케스트레이터는 첫 AI가 작업을 배분하고 필요하면 다른 AI에 검토를 요청합니다. 이 모드에서는 인식된 모든 서비스에 요청과 첨부 내용이 전송될 수 있습니다.
4. Ctrl+N으로 대화를 만들고 Ctrl+F로 검색합니다. Ctrl+V 또는 끌어놓기로 파일을 첨부합니다. Ctrl+Enter로 보냅니다. 대화 관리에서 이름, 프로젝트, 고정, 복제와 보관을 관리합니다. 휴지통에서 복원하거나 영구 삭제할 수 있습니다.

## 지원 범위

- UTF-8 텍스트와 코드, PDF 텍스트, DOCX 본문, PPTX 텍스트·노트, XLSX 셀을 읽습니다. 최대 32개, 추출한 본문 합계 20만 자입니다. 그림·스캔·배치와 수식 계산은 지원하지 않습니다.
- 답변 저장에서 Markdown, TXT, Word, Excel, PowerPoint 중 선택합니다. 제목과 문단, 표 구분자를 사용하는 기본 텍스트 내보내기입니다. 복잡한 차트나 도형을 재현하지 않습니다.
- 코드 블록이 하나인 답변에서는 코드 비교를 눌러 파일을 선택합니다. 적용 시 선택한 파일 전체를 바꾸며 같은 폴더에 원본 백업을 남깁니다. 부분 코드에는 적용하지 마세요.
- 대화 본문은 %LOCALAPPDATA%\LidRelay\Chats 에 일반 JSON으로 저장됩니다. 첨부 원본은 저장하지 않지만 답변에 내용이 인용될 수 있습니다. CLI의 읽기 전용 설정은 파일 열람을 완전히 차단하지 않습니다. 민감한 파일이나 신뢰할 수 없는 자료는 보내지 마세요.
- macOS 전체 실행기, 개발 도구 설치, 자동 다운로드 및 재개, 컴퓨터 제어, 서비스별 사용량과 자동 업데이트는 이 시험판에 포함되지 않습니다.

## Build and test

With .NET 10 SDK installed, from windows/

    dotnet run --project Tests -c Release
    dotnet publish App -c Release -r win-x64 --self-contained true -p:PublishSingleFile=true -p:IncludeNativeLibrariesForSelfExtract=true -p:EnableCompressionInSingleFile=true -o out
    .\test-windows.ps1 -Exe .\out\LidRelay.Local.exe

The last check requires a Windows desktop. Default tests use mock CLI processes. UiTests uses a clean Windows CI profile. The optional live argument for Tests contacts real accounts on the macOS build host.

설정에서는 시스템·라이트·다크 테마와 사용할 AI를 고릅니다. GPT는 로컬 Codex 모델 목록이 있으면 이를 사용하며, Claude는 모델 별칭, Gemini는 CLI 기본값을 사용합니다. 답변에서 기본 제목·굵은 글씨·코드와 표를 표시하며, 인쇄 창에서 Microsoft Print to PDF를 선택해 저장할 수 있습니다.

On first launch or in Settings, choose Install next to a missing CLI. Confirm the source to start PowerShell. The app checks the installer against a pinned SHA-256 and rescans after setup. Run `codex`, `claude` or `agy` in a new terminal to sign in. If the vendor script changes, check for a newer LidRelay build.
