use super::*;
use crate::agent::Session;
use std::fs;

fn character(hwnd: HWND, message: u32, unit: u16) -> MSG {
    MSG {
        hwnd,
        message,
        wParam: unit as usize,
        lParam: 1,
        ..Default::default()
    }
}

#[test]
fn early_commit_is_kept_until_launcher_is_ready() {
    let session = Session::new().unwrap();
    let mut panel = Panel::start(null_mut(), session.launcher(crate::TabKind::Shell).unwrap());
    panel.prefill(1);
    for ch in "취소".encode_utf16() {
        panel.key(&character(panel.hwnd, WM_IME_CHAR, ch));
    }
    panel.key(&character(panel.hwnd, WM_KEYDOWN, VK_ESCAPE));
    assert!(panel.startup_text.is_empty());
    let first = character(panel.hwnd, WM_IME_CHAR, '한' as u16);
    assert!(
        panel.key(&first),
        "first IME commit rejected during startup"
    );
    assert!(panel.key(&character(panel.hwnd, WM_CHAR, '글' as u16)));
    for ch in "🧪".encode_utf16() {
        panel.key(&character(panel.hwnd, WM_CHAR, ch));
    }
    panel.key(&character(panel.hwnd, WM_KEYDOWN, VK_BACK));
    panel.prefill(2);
    assert!(panel.queued.is_none());
    assert_eq!(String::from_utf16_lossy(&panel.startup_text), "한글");
    let start = Instant::now();
    loop {
        panel.poll(false);
        if panel
            .console
            .as_ref()
            .is_some_and(|c| c.ready && c.snapshot()["output"].as_str().unwrap().contains("한글"))
        {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "missing startup text"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

// Observe bytes received by an actual raw-mode CLI through ConPTY. The file
// belongs to the private test session; no user console or stdin is involved.
#[test]
fn raw_cli_receives_hangul_at_each_line_start() {
    let s = Session::new().unwrap();
    let output = s.dir.join("input.bin");
    let mut cmd = portable_pty::CommandBuilder::new("node");
    cmd.args([
        "-e",
        r#"const fs=require('fs');process.stdin.setRawMode(true);
process.stdin.on('data',data=>fs.appendFileSync(process.env.PROBE,data));
fs.writeFileSync(process.env.PROBE,'')"#,
    ]);
    cmd.env("PROBE", &output);
    let size = Size(90, 26);
    let mut c = Console::new(Shell::start(cmd, size).unwrap(), size);
    tests::pump(&mut c, |_| output.exists());
    let mut expected = String::new();
    for i in 0..128 {
        let line = format!("한글{i} 가A나{}\r", if i % 2 == 0 { "!" } else { "?" });
        expected.push_str(&line);
        for unit in line.encode_utf16() {
            c.char(unit);
        }
        if i < 24 {
            thread::sleep(Duration::from_millis(8));
        }
    }
    let end = Instant::now() + Duration::from_secs(3);
    loop {
        c.poll(&mut false);
        if fs::metadata(&output).unwrap().len() >= expected.len() as u64 || Instant::now() >= end {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let actual = fs::read(&output).unwrap();
    fs::remove_file(output).unwrap();
    assert_eq!(String::from_utf8_lossy(&actual), expected);
}

#[test]
fn busy_writer_preserves_commits_and_enter() {
    let session = Session::new().unwrap();
    let mut c = tests::start(&session);
    let (tx, rx) = mpsc::sync_channel(1);
    c.shell.input = tx;
    c.send("x");
    for unit in "한글\r".encode_utf16() {
        c.char(unit);
    }
    let mut got = Vec::new();
    for _ in 0..6 {
        for bytes in rx.try_iter() {
            got.extend(bytes);
        }
        c.poll(&mut false);
    }
    assert_eq!(String::from_utf8_lossy(&got), "x한글\r");
}

#[test]
fn launcher_hangul_typing_edit_and_submit() {
    let session = Session::new().unwrap();
    let size = Size(88, 25);
    let mut c = Console::new(
        Shell::start(session.launcher(crate::TabKind::Shell).unwrap(), size).unwrap(),
        size,
    );
    tests::pump(&mut c, |c| c.ready);
    for (i, line) in [
        "한글",
        "가",
        "한글abc",
        "한 글",
        "가나다라",
        "서울 123",
        "테스트",
    ]
    .iter()
    .enumerate()
    {
        let command = format!("$v='{line}X");
        for u in command.encode_utf16() {
            c.char(u);
        }
        c.send(backspace(false));
        c.send(&format!("'; if ($v -ceq '{line}') {{'CHECKED-'+{i}}}\r"));
        tests::pump(&mut c, |c| {
            c.ready
                && c.snapshot()["output"]
                    .as_str()
                    .unwrap()
                    .contains(&format!("CHECKED-{i}"))
        });
    }
}

#[test]
fn first_syllable_in_repeated_psreadline_drafts() {
    // Query the line editor itself, independent of echo, cursor width and wrapping.
    // The test key reads and clears the draft without ever executing its content.
    let script = r#"
Import-Module PSReadLine -ErrorAction Stop
function global:prompt { [Console]::Title = 'AiLauncherReady|1'; 'TEST> ' }
Set-PSReadLineKeyHandler -Chord F8 -ScriptBlock {
    $line=$null; $pos=0
    [Microsoft.PowerShell.PSConsoleReadLine]::GetBufferState([ref]$line, [ref]$pos)
    [Microsoft.PowerShell.PSConsoleReadLine]::Replace(0,$line.Length,'')
    [Console]::Title="AiLauncherCwd|$line"
}
"#;
    let mut command = portable_pty::CommandBuilder::new(
        crate::agent::find("pwsh").unwrap_or_else(|| "powershell.exe".into()),
    );
    command.args(["-NoLogo", "-NoProfile", "-NoExit", "-Command", script]);
    let mut p = Panel::start(null_mut(), command);
    let until = |p: &mut Panel, ready: fn(&Console) -> bool| {
        let start = Instant::now();
        while !p.console.as_ref().is_some_and(ready) {
            p.poll(false);
            assert!(
                start.elapsed() < Duration::from_secs(8),
                "PSReadLine timed out"
            );
            thread::sleep(Duration::from_millis(5));
        }
    };
    until(&mut p, |c| c.ready);
    for n in 0..32 {
        let draft = format!(
            "{}-{n}",
            [
                "한글",
                "가",
                "첫 글자",
                "한A글",
                "가나다 123",
                "서울",
                "ㄱㅏ",
                "abc한글"
            ][n % 8]
        );
        for unit in draft.encode_utf16() {
            let message = if unit < 128 { WM_CHAR } else { WM_IME_CHAR };
            assert!(p.key(&character(p.hwnd, message, unit)));
        }
        assert!(p.key(&character(p.hwnd, WM_IME_CHAR, '끝' as u16)));
        assert!(p.key(&character(p.hwnd, WM_KEYDOWN, VK_BACK)));
        p.console.as_mut().unwrap().send("\x1b[19~");
        until(&mut p, |c| c.changed_dir.is_some());
        assert_eq!(p.take_changed_dir().unwrap(), draft);
    }
}
