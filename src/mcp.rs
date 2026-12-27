use crate::{TabKind, wake, wide};
use serde_json::{Value, json};
use std::{
    fs::{File, OpenOptions},
    io::{self, BufRead, BufReader, Read, Write},
    os::windows::io::{AsRawHandle, FromRawHandle},
    ptr::{null, null_mut},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};
use windows_sys::Win32::{Foundation::*, Storage::FileSystem::*, System::Pipes::*};

pub type Reply = mpsc::Sender<Value>;
pub fn timeout(req: &Value) -> Option<Duration> {
    match req["arguments"].get("timeout_ms") {
        None => Some(Duration::from_secs(45)),
        Some(n) => n
            .as_u64()
            .filter(|n| (1..=300_000).contains(n))
            .map(Duration::from_millis),
    }
}
pub fn error(s: &str) -> Value {
    json!({"error":s})
}
pub struct Bridge {
    pub requests: mpsc::Receiver<(Value, Reply)>,
    name: String,
    stop: Arc<AtomicBool>,
}
fn open(name: &str) -> io::Result<File> {
    OpenOptions::new().read(true).write(true).open(name)
}
fn serve(token: &str, file: &mut File, tx: &mpsc::Sender<(Value, Reply)>) -> io::Result<()> {
    let mut line = String::new();
    BufReader::new(&mut *file)
        .take(65536)
        .read_line(&mut line)?;
    let req = serde_json::from_str::<Value>(&line)?;
    if req["token"] != token {
        return Err(io::Error::other("Wrong session"));
    }
    let req = req["request"].clone();
    let limit = timeout(&req)
        .unwrap_or_default()
        .max(Duration::from_secs(4))
        + Duration::from_secs(3);
    let (reply, rx) = mpsc::channel();
    tx.send((req, reply))
        .map_err(|_| io::Error::other("closed"))?;
    wake();
    let result = rx
        .recv_timeout(limit)
        .unwrap_or_else(|_| error("Tab closed or request timed out. Check state before retrying."));
    writeln!(file, "{result}")?;
    if unsafe { FlushFileBuffers(file.as_raw_handle()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
impl Bridge {
    pub fn new(name: &str, token: String) -> io::Result<Self> {
        let h = unsafe {
            CreateNamedPipeW(
                wide(name).as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_REJECT_REMOTE_CLIENTS,
                1,
                65536,
                65536,
                0,
                null(),
            )
        };
        if h == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let mut file = unsafe { File::from_raw_handle(h) };
        let (tx, requests) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let quit = stop.clone();
        thread::spawn(move || unsafe {
            let handle = file.as_raw_handle();
            while !quit.load(Ordering::Acquire) {
                if ConnectNamedPipe(handle, null_mut()) == 0
                    && GetLastError() != ERROR_PIPE_CONNECTED
                {
                    break;
                }
                if !quit.load(Ordering::Acquire) {
                    let _ = serve(&token, &mut file, &tx);
                }
                DisconnectNamedPipe(handle);
            }
        });
        Ok(Self {
            requests,
            name: name.into(),
            stop,
        })
    }
}
impl Drop for Bridge {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = open(&self.name);
    }
}
pub fn call(name: &str, token: &str, req: &Value) -> io::Result<Value> {
    let mut f = open(name).or_else(|_| {
        unsafe {
            WaitNamedPipeW(wide(name).as_ptr(), 1000);
        }
        open(name)
    })?;
    writeln!(f, "{}", json!({"token":token,"request":req}))?;
    let mut s = String::new();
    BufReader::new(f).read_line(&mut s)?;
    Ok(serde_json::from_str(&s)?)
}
fn reply(req: Value, kind: TabKind) -> Option<Value> {
    let id = req.get("id")?;
    let empty = json!({"type":"object","properties":{},"additionalProperties":false});
    let duration = json!({"type":"integer","minimum":1,"maximum":300000,"default":45000,"description":"Maximum wait in milliseconds. Timeout leaves the command running."});
    let result = match req["method"].as_str()? {
        "initialize" => {
            json!({"protocolVersion":req["params"]["protocolVersion"],"instructions":kind.guide(),"capabilities":{"tools":{}},"serverInfo":{"name":"aicmd","version":env!("CARGO_PKG_VERSION")}})
        }
        "ping" => json!({}),
        "tools/list" if kind == TabKind::Browser => crate::browser_mcp::tools(),
        "tools/list" => json!({"tools":[
        {"name":"shell_run","description":"Run one complete PowerShell line and wait for completion. Returns output, exit, screen, command_id and revision. For interactive programs use a short timeout_ms. If running, continue with shell_wait.","inputSchema":{"type":"object","properties":{"command":{"type":"string","minLength":1,"maxLength":4096},"timeout_ms":duration},"required":["command"],"additionalProperties":false}},
        {"name":"shell_wait","description":"Wait without polling or re-running. Default until=completion returns immediately if idle. For until=change pass the previous revision to catch changes between calls. Returns event completed, changed or timeout with the latest screen.","inputSchema":{"type":"object","properties":{"until":{"type":"string","enum":["completion","change"]},"revision":{"type":"string"},"command_id":{"type":"integer","minimum":0},"timeout_ms":duration},"additionalProperties":false}},
        {"name":"shell_read","description":"Read latest command status, directory and terminal output.","inputSchema":empty},
        {"name":"shell_screen","description":"Inspect the visible left terminal grid, cursor, scroll offset and mouse tracking. Each lines entry is one row. Coordinates start at column 1, row 1 in the top left. Wide characters occupy two cells.","inputSchema":empty},
        {"name":"shell_type","description":"Type literal single-line text into this tab's left terminal without pressing Enter. Check shell_screen first.","inputSchema":{"type":"object","properties":{"text":{"type":"string","minLength":1,"maxLength":4096}},"required":["text"],"additionalProperties":false}},
        {"name":"shell_key","description":"Send one key or chord to the left terminal, e.g. enter, escape, tab, shift+tab, space, backspace, delete, insert, left, up, home, end, pageup, pagedown, F1-F12, ctrl+c, ctrl+left, alt+b. Enter submits the current line.","inputSchema":{"type":"object","properties":{"key":{"type":"string","minLength":1,"maxLength":32},"count":{"type":"integer","minimum":1,"maximum":50}},"required":["key"],"additionalProperties":false}},
        {"name":"shell_mouse","description":"Mouse input at 1-based terminal cells from shell_screen. Drag requires to_x and to_y. Without app mouse tracking, left click on the prompt row moves the caret, double_click selects a word, drag selects text, wheel scrolls history. No desktop input.","inputSchema":{"type":"object","properties":{"action":{"type":"string","enum":["click","double_click","move","drag","scroll_up","scroll_down"]},"button":{"type":"string","enum":["left","middle","right"]},"x":{"type":"integer","minimum":1},"y":{"type":"integer","minimum":1},"to_x":{"type":"integer","minimum":1},"to_y":{"type":"integer","minimum":1},"count":{"type":"integer","minimum":1,"maximum":50}},"required":["action","x","y"],"additionalProperties":false}},
        {"name":"shell_interrupt","description":"Send Ctrl+C to a running agent command.","inputSchema":empty}
        ]}),
        "tools/call" => {
            let data = std::env::var("AICMD_PIPE")
                .map_err(io::Error::other)
                .and_then(|name| {
                    call(
                        &name,
                        &std::env::var("AICMD_TOKEN").unwrap_or_default(),
                        &req["params"],
                    )
                })
                .unwrap_or_else(|e| error(&e.to_string()));
            if kind == TabKind::Browser
                && req["params"]["name"] == "browser_screenshot"
                && let Some(image) = data["data"].as_str()
            {
                return Some(
                    json!({"jsonrpc":"2.0","id":id,"result":{"content":[{"type":"image","mimeType":"image/jpeg","data":image}]}}),
                );
            }
            let failed =
                data["event"] == "completed" && data["exit"].as_i64().is_some_and(|n| n != 0);
            json!({"isError":data.get("error").is_some()||failed,"content":[{"type":"text","text":data.to_string()}]})
        }
        _ => {
            return Some(
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Method not found"}}),
            );
        }
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}
pub fn run(kind: TabKind) -> io::Result<()> {
    for line in io::stdin().lock().lines() {
        if let Ok(req) = serde_json::from_str(&line?)
            && let Some(r) = reply(req, kind)
        {
            writeln!(io::stdout().lock(), "{r}")?;
        }
    }
    Ok(())
}

#[test]
fn tab_modes_advertise_only_their_own_tools() {
    for (kind, prefix) in [(TabKind::Shell, "shell_"), (TabKind::Browser, "browser_")] {
        let call =
            |method: &str| reply(json!({"id":1,"method":method}), kind).unwrap()["result"].clone();
        assert_eq!(call("initialize")["instructions"], kind.guide());
        let list = call("tools/list");
        let tools = list["tools"].as_array().unwrap();
        assert!(!tools.is_empty());
        assert!(
            tools
                .iter()
                .all(|tool| tool["name"].as_str().unwrap().starts_with(prefix))
        );
    }
}
