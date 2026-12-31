# LidRelay Local for Windows · 0.1 Preview

Windows 11 x64용 독립 실행 앱입니다. 맥미니와 SSH 연결은 필요 없습니다. AI 추론은 선택한 서비스에서 처리하므로 인터넷 연결과 해당 서비스의 계정이 필요합니다.

1. Windows에서 사용할 Codex CLI, Claude Code 또는 Antigravity CLI(agy)를 설치하고 로그인하세요. PowerShell에서 해당 명령이 실행되는지 확인하세요. WSL 안에만 설치된 도구는 인식하지 않습니다.
2. 압축을 풀고 LidRelay.Local.exe를 실행하세요. .NET은 포함되어 있습니다. Windows 코드 서명 전 시험판이며 Windows가 실행 경고를 표시할 수 있습니다.
3. 인식된 CLI 중 하나를 선택해 솔로로 사용하세요. 두 개 이상이면 협업에서 작성자와 검토자를 고를 수 있습니다. 협업은 두 서비스에 요청과 자료를 보내며 두 계정 모두 사용량이 발생합니다. 각 CLI의 기본 모델을 사용합니다.
4. 텍스트 첨부는 요청당 UTF-8 파일 하나, 최대 64 KiB입니다. Ctrl+Enter로 보냅니다. 답변은 복사하거나 Markdown 또는 텍스트로 저장할 수 있습니다.

대화는 %LOCALAPPDATA%\LidRelay\Chats 에 일반 JSON으로 저장됩니다. 첨부 내용은 해당 요청에만 포함하지만 답변에 인용될 수 있습니다. 민감한 파일은 첨부하지 마세요. 삭제는 이 PC의 저장본에만 적용됩니다.

현재 범위는 채팅과 텍스트 분석입니다. macOS판과 같은 프로젝트 자동 수정, 설치 승인, 외부 자료 다운로드, 컴퓨터 제어, 사용량 표시, 자동 업데이트는 포함하지 않습니다.

## Build and test

With .NET 10 SDK installed, from windows/

    dotnet run --project Tests -c Release
    dotnet publish App -c Release -r win-x64 --self-contained true -p:PublishSingleFile=true -p:IncludeNativeLibrariesForSelfExtract=true -p:EnableCompressionInSingleFile=true -o out
    .\test-windows.ps1 -Exe .\out\LidRelay.Local.exe

The last check requires an interactive Windows desktop. The normal tests use mock CLI processes. Running Tests with the live argument contacts real accounts on the macOS build host.
