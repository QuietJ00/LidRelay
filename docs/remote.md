# 두 Mac에 나눠 설치하기

[처음으로](../README.md) · [로컬 설치](local.md) · [사용법](usage.md)

**실행 Mac**은 작업과 자료를 저장하고 AI를 실행합니다. **클라이언트 Mac**은 요청을 보내고 결과를 확인합니다. 예를 들어 집의 Mac mini가 실행 Mac이고 휴대하는 MacBook이 클라이언트입니다.

두 Mac에서 각각 소스를 받습니다. 이미 저장소를 받았다면 그 폴더로 이동합니다. 양쪽에 같은 버전을 사용하세요.

```sh
git clone https://github.com/QuietJ00/LidRelay.git
cd LidRelay
```

## 1. 실행 Mac에서

[개발 도구와 AI 로그인](local.md#1-실행할-mac-준비)을 마친 뒤 다음 명령을 실행합니다. SSH로 접속할 사용자와 AI에 로그인한 사용자가 같아야 합니다.

```sh
PYTHON=python3.12 bash setup.sh remote
~/.local/bin/lidrelay models
~/.local/bin/lidrelay list
whoami
```

Claude 사용량을 조회할 때는 이 Mac에서 `~/.local/bin/lidrelay quota --setup-claude`를 실행하고 본인의 전용 폴더인지 확인합니다.

시스템 설정 → 일반 → 공유 → 원격 로그인을 켜고 해당 계정만 허용합니다. 같은 네트워크 또는 신뢰하는 VPN을 사용하세요. 공용 인터넷에 SSH 포트를 직접 개방할 필요는 없습니다. 장시간 작업을 위해 전원과 잠자기 설정도 확인하세요.

## 2. 클라이언트 Mac에서 SSH 준비

이미 키로 연결되는 SSH 별칭이 있으면 3단계로 이동하세요. 없다면 터미널에서 전용 키를 만듭니다. 기존 파일이 있다면 덮어쓰지 마세요.

```sh
mkdir -p ~/.ssh
chmod 700 ~/.ssh
ssh-keygen -t ed25519 -f ~/.ssh/id_ed25519_lidrelay
cat ~/.ssh/id_ed25519_lidrelay.pub
```

출력된 **공개 키 한 줄만** 실행 Mac의 해당 계정에 등록합니다. 실행 Mac에서 `mkdir -p ~/.ssh`, `chmod 700 ~/.ssh`를 실행하고 `nano ~/.ssh/authorized_keys`로 기존 내용 아래에 추가한 뒤 `chmod 600 ~/.ssh/authorized_keys`를 실행합니다. 개인 키는 클라이언트에만 둡니다.

클라이언트의 `~/.ssh/config`에 다음 항목을 추가합니다. `studio.local`은 실제 호스트 이름이나 VPN 주소로, `example`은 1단계의 사용자 이름으로 바꿉니다.

```sshconfig
Host studio
    HostName studio.local
    User example
    IdentityFile ~/.ssh/id_ed25519_lidrelay
    IdentitiesOnly yes
```

## 3. 클라이언트 Mac에서 연결 확인

```sh
chmod 600 ~/.ssh/config
ssh-add ~/.ssh/id_ed25519_lidrelay
ssh studio 'whoami'
ssh -o BatchMode=yes -o StrictHostKeyChecking=yes studio '~/.local/share/lidrelay/lidrelay-runner menu jobs'
```

기존 별칭과 키를 쓰면 해당 이름과 경로로 바꿉니다. 처음 만나는 호스트의 지문은 실행 Mac에서 `ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub`로 확인할 수 있습니다. 같은 키 유형의 지문이 일치할 때만 연결을 승인합니다. 마지막 명령에서 암호 입력 없이 작업 목록 JSON이 나오면 준비된 것입니다.

### SSH 인증 유지

인증이 필요할 때 **터미널에서 인증**을 누릅니다. 기본으로 선택된 **이 Mac의 키체인에 저장**을 유지하고 터미널에 키 암호를 입력하세요. macOS SSH가 지정된 키 파일과 로그인 키체인을 사용합니다. 앱은 에이전트 없이 새 연결을 확인한 뒤 해당 호스트 별칭의 선택만 기억합니다. 앱이 암호를 보관하거나 SSH 설정 파일을 변경하지 않습니다. macOS는 키 잠금을 풀 때 암호를 저장할 수 있어 이후 서버가 접속을 거부해도 키체인에 남을 수 있습니다. 키를 교체하거나 키체인이 잠겨 있으면 다시 인증해야 할 수 있습니다.

선택을 해제하면 SSH 에이전트에 1시간만 등록합니다. 이미 저장된 키체인 항목은 삭제되지 않습니다. 하드웨어 키나 별도 에이전트를 쓴다면 기존 인증 방식을 사용하세요. 새 인증을 마치기 전까지 기존 SSH 설정이 적용됩니다. 호스트 키 경고가 표시되면 지문을 별도로 확인하세요.

## 4. 클라이언트 Mac에서 앱 설치

Xcode Command Line Tools가 설치된 클라이언트의 소스 폴더에서 실행합니다. 원격판만 쓴다면 클라이언트에서 실행기 설치나 AI 로그인을 반복할 필요가 없습니다.

```sh
bash build.sh remote --install
open "$HOME/Applications/LidRelay.app"
```

첫 창에 SSH 별칭 `studio`를 입력합니다. `ssh studio` 전체를 입력하지 마세요. 메뉴 막대에서 프로젝트 창을 열고 첫 작업을 보낸 뒤 실행 Mac의 `~/.local/bin/lidrelay list`에 작업 ID가 생겼는지 확인합니다. 업로드가 끝나기 전에 맥북을 닫으면 접수가 완료되지 않을 수 있습니다.

연결이 끊긴 뒤에는 VPN 또는 네트워크를 복구하고 새로고침합니다. 재제출 전에 작업 목록부터 확인하세요. 다른 실행 Mac으로 바꾸려면 설정의 **SSH 호스트 설정**에서 별칭을 변경하고 다시 실행합니다. 새 호스트에는 해당 호스트의 기록이 표시됩니다.

[단계별 AI와 모델 설정](usage.md#단계별-모델-설정) · [서비스별 사용량 연동](usage.md#사용량-연동)
