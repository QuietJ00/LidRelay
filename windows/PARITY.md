# Windows Local과 macOS Local 대조

비교 기준은 macOS 17.7.0의 로컬판과 Windows 미리보기다. SSH 전용 기능은 제외했다. 아래 표는 구현 경로를 대조한 결과다. 테스트 이름이 없는 항목은 실제 동작이나 동등 성능을 보증하지 않는다.

| 맥 기능과 구현 위치 | Windows 구현과 확인 방법 | 남은 차이 |
|---|---|---|
| AI 검색, 설정, 설치 · AppPreferences, Models | Connections, Preferences, CliInstall. 테스트용 설치 파일, 재검색, 켜기와 끄기 | 실계정 로그인, 버전 갱신, 백그라운드 업데이트 미검증 |
| 모델과 추론 · Solo, ModelPreferences | Options. 잘못된 값 배제 | GPT 로컬 캐시, Claude 별칭, Gemini 기본값만 지원. 단계별 프로필과 동적 승급 없음 |
| 솔로 · Solo | Session.Run. 모의 프로세스의 UTF-8 입출력, 종료 검사 | 인증된 3사별 처리 시간과 답변 품질 미측정 |
| 협업 · routing, pipeline | Pipeline.Run 및 Session.Run. 작성자/검토자 분리, 계획 실패 시 직접 응답, 검토 실패 시 원문 | 사용량·성공률 기반 배분, 교차 토론, 목표와 비용 제어 없음 |
| 실시간 답변과 진행 · LiveAnswer, Activity | 단계 문자열 및 중지. 취소 테스트 | 토큰 단위 표시, 실시간 연결망 없음 |
| 중단 후 재개 · runtime, liveness | 현재 요청 취소와 메모리 초안 | 프로세스 종료 후 재개, 한도 회복 대기, 백그라운드 실행 없음 |
| 프로젝트, 검색 · ProjectSpace, dashboard | Library, Chat.Load. 검색, 손상 기록 격리, 2천 문답 검사 | 모든 기록을 시작 시 메모리에 유지. 프로젝트 기억 및 원문 인용 검색 없음 |
| 분기, 복제, 보관, 휴지통 · Revisions | Chat.Fork, Library. 분기, 필터, 삭제 검사 | 첨부 원본 유지, 일괄 비우기 없음 |
| 대화 보기 · TranscriptScroll | Main.Render. 최초 최근 24개, 이전 내용 추가, 500문답 창 검사 | 위로 이동 시 추가 버튼. 연속 가상 스크롤 미구현 |
| 첨부 · Paste, intake, reference_page | Inputs. 드롭, 붙여넣기, 일괄 실패, UTF-8, PDF 텍스트, Office XML | 그림, OCR, 압축 프로젝트, 페이지 렌더, 일부 비표준 경로 미지원. PPTX 순서와 발표자 메모는 관계를 따라 읽음. 파일 수와 글자 제한은 README 참조 |
| 답변 표시 · RichAnswer | Answer. 제목, 굵게, 코드, 단순 표, 복사 | 수식 조판, 대화형 요소, 출처 이동 없음 |
| 문서 제작 · production, output | Export. Markdown, TXT, DOCX, XLSX, PPTX 저장과 다시 읽기, 인쇄 | 텍스트 중심. PDF 직접 제작, 디자인·도형·이미지 품질 검사 없음 |
| 코드 · pipeline/workspace | Change. 단일 파일 교체, 원본 변경 거부, 백업 | 여러 파일 변경, 빌드, 테스트, APK 및 결과물 검증 없음 |
| 실시간 결과 · Preview, AndroidPreview | 저장 및 코드 비교 창 | 진행 중 미리보기, 기기 조작, 버전 비교 없음 |
| 실행 승인과 다운로드 · Permissions, guard | 설치/파일 교체 시 사용자 확인 | 격리 실행기, 승인 후 재개, SDK 및 자료 다운로드 없음 |
| 스킬, MCP, 명령 · SkillPreferences, SlashToken | 전용 관리 화면 없음 | 맥 실행기의 도구 호출과 사용자 승인 체계 필요 |
| 웹과 앱 조작 · WebEncoder, Control | 없음 | 브라우저, 앱 제어, 권한과 기록 관리 필요 |
| 사용량과 예약 · Usage, Panel, Schedules | 오류 시 일부 사용량 안내 | 트레이, 제공자별 남은 시간, 예약, 알림 없음 |
| 테마와 접근성 · Style, LayoutProbe | WPF 설정, 라이트·다크, 키보드, UI 자동 검사 | 한국어 UI만 제공. 내레이터, 고배율 실기기 미검증 |
| 배포 · Update | x64 테스트 빌드 실행 검사 | 자동 업데이트와 서명된 정식 배포 미지원 |

## 재측정 방법

Windows 폴더에서 아래 명령을 실행한다. UI 검사는 비어 있는 Windows CI 사용자에서만 실행한다.

    dotnet run --project Tests -c Release
    dotnet run --project UiTests -c Release

BENCH 출력은 500문답 저장, 최근 문맥 생성, 5천 대화 검색의 예열 후 9회 중앙값과 스레드당 할당량을 기록한다. 1천 대화의 2천 문답 읽기와 검색, 실제 WPF 창을 다시 열어 500문답을 선택하는 시간은 각각 단일 관측이다. 시간은 장비와 부하에 따라 달라진다. CI는 시간 자체 대신 내용 보존과 최초 그리는 항목 수를 검사한다.

맥 실행기는 파일과 단계 기록을 포함한 체크포인트를 읽고 Windows는 대화 JSON만 읽는다. 서로 다른 작업량으로 측정된 시간을 속도 순위로 사용하지 않는다. 실모델 비교에는 같은 모델 버전, 추론 설정, 로그인 상태, 동일한 과제와 입력, 반복 실행 및 산출물 검증이 필요하다.
