# AiCmd

Windows용 분할 터미널입니다. 처음 실행하면 양쪽에 빈 PowerShell 프롬프트가 열리고 다음부터는 이전 탭을 복원합니다. 오른쪽 상단에서 에이전트를 선택하면 실행 명령이 입력됩니다. 명령을 확인하거나 수정한 뒤 Enter를 누르면 실행됩니다.

## 실행

`dist` 폴더 전체를 원하는 위치에 복사하세요. `aicmd.exe`와 같은 폴더에 `conpty.dll`과 `OpenConsole.exe`가 있어야 일부 Windows 10 환경에서 OpenCode 종료 시 발생하는 콘솔 충돌을 피할 수 있습니다. 저장된 세션이 없으면 두 패널이 실행 폴더에서 시작합니다.

```powershell
.\dist\aicmd.exe
.\dist\aicmd.exe codex
.\dist\aicmd.exe claude
```

인수 없이 실행하면 마지막으로 닫은 창의 탭 순서, 선택한 탭, 분할 비율, 각 PowerShell의 작업 폴더와 브라우저의 HTTP(S) 주소를 복원합니다. 삭제된 폴더는 실행 폴더로 대체합니다. 에이전트, 이전 명령, 작성 중인 입력은 자동으로 실행하거나 복원하지 않습니다.

시작할 때 창을 먼저 표시합니다. 저장된 폴더를 확인하는 동안 Esc를 누르면 이번 창에서 복원을 건너뜁니다. 복원을 건너뛰거나 세션을 읽지 못하면 기존 파일 보호를 위해 해당 창의 자동 저장이 꺼집니다. 임시 파일이나 MCP 연결을 만들지 못하면 기본 PowerShell 모드로 시작하고 에이전트 버튼과 자동 저장을 끕니다. 오류 원인은 창 제목에 표시됩니다.

세션 정보는 `%LOCALAPPDATA%\AiCmd\session.json`에 저장합니다. 변경 사항을 2초마다 확인하고 정상 종료할 때 다시 저장합니다. 웹 주소의 쿼리와 페이지 위치도 파일에 포함됩니다. 사용자명이나 비밀번호가 포함된 URL은 저장하지 않습니다. 초기화하려면 모든 AiCmd 창을 닫고 이 파일을 삭제하세요.

인수를 지정하면 저장된 세션을 읽거나 덮어쓰지 않습니다. `powershell`을 지정하면 현재 폴더에 새 Shell 탭으로 시작합니다. `codex`, `claude`, `opencode`, `pi`를 지정하면 첫 탭 오른쪽에 해당 에이전트의 명령을 미리 입력합니다.

## 자동 승인

미리 입력된 명령에는 자동 승인 옵션이 포함됩니다. 전역 CLI 설정은 변경하지 않습니다. 신뢰하는 작업 폴더에서만 실행하세요. Enter로 실행한 뒤에는 파일 변경과 명령 실행이 추가 확인 없이 진행될 수 있습니다.

| CLI | 시작 옵션 | 적용 범위 |
| --- | --- | --- |
| Codex | `--dangerously-bypass-approvals-and-sandbox` | 승인 요청과 내장 샌드박스 생략 |
| Claude | `--dangerously-skip-permissions` | 도구 권한 확인 생략 |
| OpenCode | `--auto` | 명시적으로 거부된 권한을 제외하고 자동 승인 |
| Pi | `-a` | 프로젝트 로컬 파일 신뢰. 확장 자체의 승인 규칙은 유지 |

## 조작

| 조작 | 기능 |
| --- | --- |
| 오른쪽 상단 Codex / Claude / OPCode / Pi | 현재 탭 오른쪽에 명령만 입력합니다. OPCode는 OpenCode용이며 설치되지 않은 CLI는 회색으로 표시됩니다. |
| 상단 ＋ 클릭 또는 오른쪽 클릭 | Shell / Browser 중 하나를 선택합니다. |
| Ctrl+Shift+T | Shell 탭을 엽니다. |
| Ctrl+Shift+B | Browser 탭을 엽니다. |
| Ctrl+L | 웹페이지에서 주소창으로 이동합니다. |
| Ctrl+Tab / Ctrl+Shift+Tab | 다음 탭 / 이전 탭 |
| 탭의 × 또는 Ctrl+Shift+W | 탭과 자식 프로세스 종료 |
| 가운데 경계선 드래그 | 기본 좌우 비율은 Shell 50:50, Browser 70:30입니다. 조절한 비율은 탭마다 유지됩니다. |
| 마우스 휠 | 포인터가 있는 패널의 출력 기록을 스크롤합니다. 전체 화면 프로그램이 마우스 입력을 지원하면 휠 이벤트를 전달합니다. |
| 마우스로 선택 후 Ctrl+C 또는 Ctrl+Shift+C | 선택한 내용을 복사하고 실행 중인 프로그램은 유지 |
| Ctrl+V 또는 Ctrl+Shift+V | 붙여넣기 |
| 선택 영역 없이 Ctrl+C | 현재 패널에 중단 입력 전송 |

버튼은 빈 줄이나 수정하지 않은 기본 명령만 교체합니다. 직접 편집한 줄은 먼저 지우세요. 실행 중인 에이전트는 그대로 유지됩니다. 다른 명령을 입력하려면 PowerShell 프롬프트로 돌아오거나 ＋로 새 탭을 여세요.

## Browser 탭

왼쪽에는 WebView2, 오른쪽에는 에이전트 실행용 PowerShell이 열립니다. 주소창에 `localhost:3000`, 웹 주소 또는 검색어를 입력하고 Enter를 누르세요. 일반 검색어는 Google로 전송됩니다. 주소창 왼쪽 버튼으로 이전 페이지, 다음 페이지, 새로고침을 사용할 수 있습니다.

Browser 탭을 처음 열 때 Microsoft Edge WebView2 Runtime이 필요합니다. 탭 간에 로그인과 쿠키를 공유하며 프로필은 `%LOCALAPPDATA%\AiCmd\WebView2`에 저장됩니다. 다른 탭으로 전환하면 브라우저 절전을 요청하므로 백그라운드 작업이 일시 정지될 수 있습니다.

### Browser 탭 에이전트 연동

오른쪽에서 Codex, Claude, OpenCode 또는 Pi를 선택하고 Enter로 실행하면 AiCmd가 이 탭 전용 MCP 서버(`--mcp-browser`)와 사용 지침을 제공합니다. 예를 들어 “왼쪽 페이지를 aicmd의 browser_read로 읽고 제목과 링크를 정리해 줘”라고 요청할 수 있습니다.

| 도구 | 기능 |
|---|---|
| `browser_navigate`, `browser_search` | HTTP(S) 주소 이동, Google 검색 |
| `browser_read`, `browser_wait` | 페이지 제목, 주소, 본문과 CSS 선택자 확인, 지정한 조건 대기 |
| `browser_click`, `browser_fill`, `browser_key` | 요소 클릭, 입력값 교체, Enter 등 키 전송 |
| `browser_scroll`, `browser_history` | 세로 스크롤, 뒤로 가기, 앞으로 가기, 새로고침 |
| `browser_screenshot`, `browser_evaluate` | 웹뷰 화면 캡처, 페이지에서 JavaScript 식 평가 |

각 탭의 MCP 요청은 전용 파이프에서 해당 WebView2로 전달됩니다. 디버깅 포트를 열지 않으며 탭이 바뀌어도 제어 대상이 유지됩니다. 비활성 탭은 요청이 들어오면 절전에서 복귀합니다. CSS 선택자는 기본 문서에 적용됩니다.

에이전트의 기존 자동 승인 옵션이 유지됩니다. 웹페이지에 로그인하면 에이전트가 그 세션에서 내용을 읽고 동작을 실행할 수 있습니다. 탭끼리 쿠키와 사이트 저장소를 공유하므로 서로 다른 계정을 격리하는 용도로는 사용할 수 없습니다. 브라우저 MCP 연결은 에이전트가 별도로 사용하는 로컬 도구를 제한하지 않습니다.

빌드 후 `pwsh -File .\Test-Browser.ps1`로 두 탭의 MCP 연결과 제어 대상 분리를 확인합니다. Node.js와 WebView2 Runtime이 필요합니다.

## Shell 탭 에이전트 연동

Enter로 에이전트를 실행하면 CLI가 같은 실행 파일을 `--mcp` 모드로 시작합니다. 별도 서버 설치나 전역 MCP 설정 변경은 필요 없습니다. 에이전트에게 “aicmd의 shell_run으로 Get-Location을 실행해 줘”라고 요청해 연결을 확인할 수 있습니다.

- `shell_run`은 한 줄짜리 PowerShell 명령을 최대 4,096자까지 받습니다. 왼쪽 입력 줄에 작성 중인 내용이 있으면 실행을 거절합니다.
- `shell_run`은 기본 45초 동안 완료를 기다립니다. 완료되면 즉시 종료 코드, 출력, 현재 화면을 반환합니다. `timeout_ms`로 1~300,000ms 사이의 대기 시간을 지정할 수 있습니다. 대기 시간이 지나도 명령은 계속 실행됩니다.
- `shell_wait`은 명령을 다시 실행하지 않고 완료나 화면 변화를 기다립니다. `shell_read`는 즉시 상태를 읽고 `shell_interrupt`는 중단을 요청합니다.
- 결과는 터미널 화면에서 수집합니다. 최근 기록 300줄과 현재 화면 범위에서 최대 24,000바이트를 반환합니다. 전체 로그가 필요하면 파일에도 저장하세요.
- CLI가 내장 셸을 선택하면 왼쪽에 표시되지 않습니다. 에이전트의 MCP 도구 사용 승인 설정을 확인하세요. 왼쪽 PowerShell에는 앱을 실행한 Windows 사용자의 권한이 적용됩니다. CLI 내장 셸의 샌드박스가 이 PowerShell까지 보호하지는 않습니다.

### 왼쪽 터미널 조작과 결과 확인

에이전트는 같은 탭 왼쪽 터미널만 조작합니다. Windows 마우스 포인터나 다른 프로그램의 키보드 포커스를 바꾸지 않습니다. 입력을 보내기 전에 `shell_screen`으로 현재 줄과 커서 위치를 확인하세요. 입력 도구는 사용자가 작성 중인 줄도 편집하거나 실행할 수 있습니다.

| MCP 도구 | 사용 예 | 동작 |
| --- | --- | --- |
| `shell_screen` | `{}` | 표시 중인 화면과 커서, 마우스 모드를 확인합니다. |
| `shell_type` | `{"text":"Get-Location"}` | 한 줄을 입력합니다. Enter는 별도로 보냅니다. |
| `shell_key` | `{"key":"enter"}` | Enter, 방향키, 기능키, Ctrl+C 등을 전송합니다. 반복 횟수는 `count`로 지정합니다. |
| `shell_mouse` | `{"action":"click","x":4,"y":3}` | 왼쪽 위가 (1, 1)인 문자 셀 좌표를 사용합니다. |
| `shell_mouse` | `{"action":"drag","x":4,"y":3,"to_x":8,"to_y":3}` | 마우스 추적을 지원하는 프로그램에 드래그를 전송합니다. 일반 셸에서는 선택한 텍스트를 돌려줍니다. |
| `shell_mouse` | `{"action":"scroll_down","x":4,"y":3,"count":2}` | 프로그램에 휠 입력을 보내거나 터미널 기록을 스크롤합니다. |

입력 후 응답에는 최근 출력인 `output`, 화면의 행별 텍스트인 `screen.lines`, 커서 위치인 `screen.cursor`, 작업 경로인 `cwd`가 포함됩니다. `exit`는 마지막으로 확인한 종료 코드입니다. 텍스트 입력이나 클릭만으로 새 종료 코드가 생기지는 않습니다. `shell_key`로 Enter를 보낼 때는 최대 4초 동안 결과를 기다립니다. 화면에 나온 민감한 정보도 에이전트가 읽을 수 있습니다.

### 주기적인 조회 없이 기다리기

빌드처럼 완료를 기다릴 때는 `shell_run`을 사용합니다. `event`가 `timeout`이고 `running`이 참이면 반환된 `command_id`를 사용해 `shell_wait`을 호출합니다. 예를 들어 명령 ID가 3이면 `{"command_id":3}`을 전달합니다. 완료된 경우 `event`는 `completed`입니다. 다른 명령으로 바뀌면 오류를 반환합니다.

입력이 필요한 프로그램은 `shell_run`에 `"timeout_ms":1000`을 지정하세요. 다음 화면을 기다릴 때는 `shell_wait`에 `{"until":"change","revision":"직전 응답의 revision 값"}`을 전달합니다. 호출 사이에 이미 화면이 바뀌었다면 바로 `changed`를 반환합니다. 대기 시간 동안 같은 탭의 MCP 호출은 순차 처리됩니다. 시간이 만료되면 최신 화면을 반환하며, 이후 결과는 다시 `shell_wait`으로 받을 수 있습니다.
- PowerShell의 PSReadLine과 F12 키를 명령 전달에 사용합니다. PowerShell 7이 있으면 우선 사용합니다. OpenCode 1.19.6과 Pi 1.10.0에서 CLI와 AiCmd MCP 서버가 시작되는 것을 확인했습니다. Pi는 `registerMcpServer` 확장 API를 사용합니다.

## 빌드 및 검사

배포 ZIP에는 x64용 Visual C++ 런타임인 `vcruntime140.dll`과 `vcruntime140_1.dll`도 들어 있습니다. 두 파일을 실행 파일과 같은 폴더에 두세요. WebView2 Runtime은 별도입니다.

Windows x64, Rust MSVC 도구 체인과 Visual Studio C++ 빌드 도구가 필요합니다. 빌드 시 `VCToolsRedistDir` 또는 `vswhere`로 Visual C++ 재배포용 DLL을 찾습니다. Build.ps1은 첫 빌드에서 NuGet의 Microsoft.Windows.Console.ConPTY 패키지를 받아 SHA-256을 확인한 뒤 x64 파일과 라이선스를 `dist`에 복사합니다.

`cargo build`로 직접 빌드해도 실행 파일 옆에 `conpty.dll`과 `OpenConsole.exe`가 설치됩니다. 두 파일이 없으면 일부 Windows 환경에서 에이전트가 입력창을 고정한 채 출력하는 내용이 스크롤 기록에 남지 않습니다. 런타임 파일이나 라이선스가 누락되면 소스를 수정하지 않아도 다음 빌드에서 복구됩니다. 실행 중인 AiCmd는 같은 내용의 파일을 그대로 사용할 수 있습니다. 실행 파일이나 DLL의 버전이 바뀌면 AiCmd를 종료한 뒤 다시 빌드하세요.

```powershell
.\Build.ps1 -Test
.\Test-Startup.ps1
.\Test-Runtime.ps1
```

`Test-Runtime.ps1`은 별도 빌드 폴더에서 실행 중인 런타임의 재사용과 누락 파일 복구를 확인합니다. `Test-Copy.ps1`은 실제 클립보드와 Codex를 사용해 복사 재시도와 스크롤을 검사합니다. `Test-Launcher.ps1`에서 Codex나 Claude의 로그인, 폴더 신뢰 또는 권한 확인이 필요하면 `-Interactive` 옵션으로 창을 열어 확인할 수 있습니다.

WebView2 통합 테스트는 `cargo test --release --locked webview_tabs -- --ignored`로 별도 실행합니다. 로컬 HTTP 페이지를 열어 탭 전환과 닫기를 확인합니다.

테스트는 실제 ConPTY와 PowerShell, 숨겨진 Win32 창을 사용합니다. 실행 파일만 빌드할 때는 `-Test`를 생략합니다.
