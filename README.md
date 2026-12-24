# AiCmd

Windows용 분할 터미널입니다. 기본으로 양쪽에 빈 PowerShell 프롬프트가 열립니다. 오른쪽 상단에서 에이전트를 선택하면 실행 명령이 입력됩니다. 명령을 확인하거나 수정한 뒤 Enter를 누르면 실행됩니다.

## 실행

`dist` 폴더 전체를 원하는 위치에 복사하세요. `aicmd.exe`와 같은 폴더에 `conpty.dll`과 `OpenConsole.exe`가 있어야 일부 Windows 10 환경에서 OpenCode 종료 시 발생하는 콘솔 충돌을 피할 수 있습니다. 작업할 폴더에서 실행하면 두 패널이 그 폴더에서 시작합니다.

```powershell
.\dist\aicmd.exe
.\dist\aicmd.exe codex
.\dist\aicmd.exe claude
```

인수 없이 실행하거나 `powershell`을 지정하면 PowerShell로 시작합니다. `codex`, `claude`, `opencode`, `pi`를 지정하면 첫 탭 오른쪽에 해당 에이전트의 명령을 미리 입력합니다.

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
| 상단 ＋ 클릭 또는 Ctrl+Shift+T | 빈 PowerShell 탭을 바로 엽니다. |
| 상단 ＋ 오른쪽 클릭 | 새 탭에서 사용할 PowerShell 또는 에이전트를 선택합니다. |
| Ctrl+Tab / Ctrl+Shift+Tab | 다음 탭 / 이전 탭 |
| 탭의 × 또는 Ctrl+Shift+W | 탭과 자식 프로세스 종료 |
| 가운데 경계선 드래그 | 좌우 폭 조정 |
| 마우스 휠 | 포인터가 있는 패널의 출력 기록을 스크롤합니다. 전체 화면 프로그램이 마우스 입력을 지원하면 휠 이벤트를 전달합니다. |
| 마우스로 선택 후 Ctrl+C 또는 Ctrl+Shift+C | 선택한 내용을 복사하고 실행 중인 프로그램은 유지 |
| Ctrl+V 또는 Ctrl+Shift+V | 붙여넣기 |
| 선택 영역 없이 Ctrl+C | 현재 패널에 중단 입력 전송 |

버튼은 빈 줄이나 수정하지 않은 기본 명령만 교체합니다. 직접 편집한 줄은 먼저 지우세요. 실행 중인 에이전트는 그대로 유지됩니다. 다른 명령을 입력하려면 PowerShell 프롬프트로 돌아오거나 ＋로 새 탭을 여세요.

## 에이전트 연동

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

Windows x64, Rust MSVC 도구 체인과 Visual Studio C++ 빌드 도구가 필요합니다. Build.ps1은 첫 빌드에서 NuGet의 Microsoft.Windows.Console.ConPTY 패키지를 받아 SHA-256을 확인한 뒤 x64 파일과 라이선스를 `dist`에 복사합니다.

```powershell
.\Build.ps1 -Test
```

테스트는 실제 ConPTY와 PowerShell, 숨겨진 Win32 창을 사용합니다. 실행 파일만 빌드할 때는 `-Test`를 생략합니다.
