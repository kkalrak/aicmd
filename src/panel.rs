use crate::{
    mcp::{Reply, error},
    render::{CH, CW, PAD, Renderer},
    shell::{Shell, Size},
    wake, wide,
};
use alacritty_terminal::{
    Term,
    event::{Event, EventListener},
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point, Side},
    selection::{Selection, SelectionType},
    term::{Config, TermMode},
    vte::ansi::Processor,
};
use serde_json::{Value, json};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    ptr::null_mut,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{DataExchange::*, Memory::*},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
mod control;
#[cfg(test)]
mod typing_tests;
fn backspace(ctrl: bool) -> &'static str {
    // ConPTY maps DEL to Backspace and BS to Ctrl+Backspace.
    if ctrl { "\x08" } else { "\x7f" }
}
// IME commits can arrive synchronously inside DispatchMessage/GetMessage.
// Save them until the next safe point, ahead of any queued Enter or Backspace.
thread_local! {
    static SENT_CHARS: std::cell::RefCell<Vec<MSG>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub fn take_sent_chars() -> Vec<MSG> {
    SENT_CHARS.take()
}
unsafe extern "system" fn window(h: HWND, m: u32, w: usize, l: isize) -> isize {
    unsafe {
        match m {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                BeginPaint(h, &mut ps);
                EndPaint(h, &ps);
                PostMessageW(h, WM_APP + 7, 0, 0);
                0
            }
            WM_SETFOCUS | WM_KILLFOCUS => {
                PostMessageW(h, WM_APP + 7, 0, 0);
                0
            }
            WM_CHAR | WM_IME_CHAR => {
                SENT_CHARS.with_borrow_mut(|chars| {
                    chars.push(MSG {
                        hwnd: h,
                        message: m,
                        wParam: w,
                        lParam: l,
                        ..Default::default()
                    })
                });
                wake();
                0
            }
            WM_ERASEBKGND => 1,
            _ => DefWindowProcW(h, m, w, l),
        }
    }
}
struct Events {
    input: mpsc::SyncSender<Vec<u8>>,
    titles: mpsc::Sender<String>,
}
impl EventListener for Events {
    fn send_event(&self, e: Event) {
        match e {
            Event::Title(t) => {
                let _ = self.titles.send(t);
            }
            Event::PtyWrite(t) => {
                let _ = self.input.try_send(t.into_bytes());
            }
            // ConPTY can deliver OSC color replies as keystrokes to the foreground CLI.
            Event::ColorRequest(..) => {}
            _ => {}
        }
    }
}
struct Feedback {
    reply: Reply,
    start: Instant,
    info: Value,
    wait_for_prompt: bool,
    awaiting_echo: bool,
}
struct Wait {
    reply: Reply,
    deadline: Instant,
    revision: Option<String>,
    was_busy: bool,
    inspect: bool,
}
fn revision(screen: &Value) -> String {
    let mut hash = DefaultHasher::new();
    screen.hash(&mut hash);
    format!("{:016x}", hash.finish())
}
struct Console {
    wheel_delta: i32,
    shell: Shell,
    term: Term<Events>,
    parser: Processor,
    high: Option<u16>,
    pending_input: Vec<u8>,
    titles: mpsc::Receiver<String>,
    ready: bool,
    initialized: bool,
    selected: Option<usize>,
    changed_dir: Option<String>,
    cwd: String,
    id: u64,
    exit: Option<i32>,
    pending: Option<Wait>,
    feedback: Option<Feedback>,
    last_output: Instant,
    running: bool,
}
impl Console {
    fn new(shell: Shell, size: Size) -> Self {
        let (tx, titles) = mpsc::channel();
        let term = Term::new(
            Config {
                scrolling_history: 2000,
                ..Default::default()
            },
            &size,
            Events {
                input: shell.input.clone(),
                titles: tx,
            },
        );
        Self {
            wheel_delta: 0,
            shell,
            term,
            parser: Processor::new(),
            high: None,
            pending_input: Vec::new(),
            titles,
            ready: false,
            initialized: false,
            selected: None,
            changed_dir: None,
            cwd: String::new(),
            id: 0,
            exit: None,
            pending: None,
            feedback: None,
            last_output: Instant::now(),
            running: false,
        }
    }
    fn wheel(&mut self, delta: i32, x: i32, y: i32) {
        self.wheel_delta += delta;
        let ticks = self.wheel_delta / 120;
        self.wheel_delta %= 120;
        if ticks == 0 {
            return;
        }
        let mode = *self.term.mode();
        // Arrow keys can recall a previous prompt. Only send actual mouse reports.
        if mode.contains(TermMode::ALT_SCREEN) && mode.intersects(TermMode::MOUSE_MODE) {
            let col = ((x - PAD) / CW).clamp(0, self.term.columns() as i32 - 1) as usize + 1;
            let row = ((y - PAD) / CH).clamp(0, self.term.screen_lines() as i32 - 1) as usize + 1;
            if let Ok(bytes) =
                control::report(mode, if ticks > 0 { 64 } else { 65 }, col, row, false)
            {
                let _ = self
                    .shell
                    .input
                    .try_send(bytes.repeat(ticks.unsigned_abs() as usize));
            }
        } else {
            self.term.scroll_display(Scroll::Delta(3 * ticks));
        }
    }
    fn send(&mut self, text: &str) {
        self.term.scroll_display(Scroll::Bottom);
        self.term.selection = None;
        if text.contains('\r') {
            self.ready = false;
        }
        self.pending_input.extend_from_slice(text.as_bytes());
        self.flush_input();
    }
    // Preserve keyboard order when the PTY writer is temporarily busy. Retrying
    // on a timer also works for a quiet CLI that produces no output.
    fn flush_input(&mut self) {
        if !self.pending_input.is_empty()
            && let Err(mpsc::TrySendError::Full(bytes)) = self
                .shell
                .input
                .try_send(std::mem::take(&mut self.pending_input))
        {
            self.pending_input = bytes;
        }
    }
    fn char(&mut self, unit: u16) {
        if (0xd800..=0xdbff).contains(&unit) {
            self.high = Some(unit);
            return;
        }
        let text = if let Some(hi) = self.high.take() {
            String::from_utf16_lossy(&[hi, unit])
        } else {
            String::from_utf16_lossy(&[unit])
        };
        self.send(&text)
    }
    fn snapshot(&self) -> Value {
        let grid = self.term.grid();
        let start = Point::new(Line(-(grid.history_size().min(300) as i32)), Column(0));
        let end = Point::new(grid.cursor.point.line, grid.last_column());
        let screen = self.term.bounds_to_string(start, end);
        let marker = format!("[ai:{}]", self.id);
        let tail = screen
            .rsplit_once(&marker)
            .map_or(&*screen, |(_, t)| t)
            .trim();
        let cut = tail.ceil_char_boundary(tail.len().saturating_sub(24000));
        let view = self.screen();
        json!({"command_id":self.id,"revision":revision(&view),"running":self.running || (!self.ready && !self.cwd.is_empty()),"ready":self.ready,"cwd":self.cwd,"exit":self.exit,"output":&tail[cut..],"screen":view})
    }
    fn request(&mut self, req: Value, reply: Reply, dir: &Path) {
        let Some(limit) = crate::mcp::timeout(&req) else {
            let _ = reply.send(error("timeout_ms must be 1..300000"));
            return;
        };
        let result = match req["name"].as_str() {
            Some("shell_wait") => {
                let args = &req["arguments"];
                if args
                    .get("command_id")
                    .is_some_and(|id| id.as_u64() != Some(self.id))
                {
                    error("Command changed; inspect shell_read")
                } else {
                    let baseline = match args.get("until").map(Value::as_str) {
                        None | Some(Some("completion")) => None,
                        Some(Some("change")) => Some(
                            args["revision"]
                                .as_str()
                                .map(str::to_owned)
                                .unwrap_or_else(|| revision(&self.screen())),
                        ),
                        _ => {
                            let _ = reply.send(error("until must be completion or change"));
                            return;
                        }
                    };
                    self.pending = Some(Wait {
                        reply,
                        deadline: Instant::now() + limit,
                        revision: baseline,
                        was_busy: !self.ready,
                        inspect: true,
                    });
                    return;
                }
            }
            Some("shell_read") => self.snapshot(),
            Some("shell_screen") => self.snapshot(),
            Some(name @ ("shell_type" | "shell_key" | "shell_mouse" | "shell_interrupt")) => {
                let input = if name == "shell_interrupt" {
                    if self.running || !self.ready {
                        self.write_input(vec![3])
                    } else {
                        Err("Shell is idle")
                    }
                } else {
                    self.control(name, &req["arguments"])
                };
                match input {
                    Ok(info) => {
                        let wait = name == "shell_interrupt"
                            || (name == "shell_key"
                                && matches!(
                                    req["arguments"]["key"]
                                        .as_str()
                                        .map(str::to_ascii_lowercase)
                                        .as_deref(),
                                    Some("enter" | "return" | "ctrl+m")
                                ));
                        self.feedback = Some(Feedback {
                            reply,
                            start: Instant::now(),
                            info,
                            wait_for_prompt: wait,
                            awaiting_echo: name == "shell_type" && self.ready,
                        });
                        return;
                    }
                    Err(e) => error(e),
                }
            }
            Some("shell_run") if self.ready && !self.running => {
                let command = req["arguments"]["command"].as_str().unwrap_or("");
                if command.trim().is_empty()
                    || command.chars().count() > 4096
                    || command.chars().any(char::is_control)
                {
                    error("Expected a single PowerShell line")
                } else {
                    self.id += 1;
                    let file = dir.join("request.json");
                    if !self.pending_input.is_empty()
                        || std::fs::write(
                            &file,
                            json!({"id":self.id,"command":command}).to_string(),
                        )
                        .is_err()
                        || self.shell.input.try_send(b"\x1b[24~".to_vec()).is_err()
                    {
                        let _ = std::fs::remove_file(file);
                        error("Cannot submit command")
                    } else {
                        self.running = true;
                        self.ready = false;
                        self.exit = None;
                        self.pending = Some(Wait {
                            reply,
                            deadline: Instant::now() + limit,
                            revision: None,
                            was_busy: true,
                            inspect: false,
                        });
                        return;
                    }
                }
            }
            _ => error("Shell busy, unavailable or invalid tool"),
        };
        let _ = reply.send(result);
    }
    fn poll(&mut self, dirty: &mut bool) -> bool {
        self.flush_input();
        for n in 0..32 {
            match self.shell.out.try_recv() {
                Ok(bytes) => {
                    if let Some(w) = &mut self.pending {
                        w.inspect = true;
                    }
                    self.last_output = Instant::now();
                    self.parser.advance(&mut self.term, &bytes);
                    *dirty = true;
                    if n == 31 {
                        wake();
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(_) => return false,
            }
        }
        // An interrupted TUI can exit without ending its synchronized update.
        // Flush the buffered PowerShell prompt even if the PTY goes quiet.
        if self
            .parser
            .sync_timeout()
            .sync_timeout()
            .is_some_and(|at| Instant::now() >= at)
        {
            self.parser.stop_sync(&mut self.term);
            *dirty = true;
        }
        while let Ok(t) = self.titles.try_recv() {
            if let Some((_, ready)) = t.split_once("AiLauncherReady|") {
                self.ready = true;
                self.initialized = true;
                if let Some((_, path)) = ready.split_once('|') {
                    self.changed_dir = Some(path.into());
                }
                continue;
            }
            if let Some((_, path)) = t.split_once("AiLauncherCwd|") {
                self.changed_dir = Some(path.into());
                continue;
            }
            if let Some((_, arg)) = t.split_once("AiLauncherSelected|") {
                self.selected = arg
                    .split('|')
                    .next()
                    .and_then(|v| v.parse().ok())
                    .filter(|&i| i < 4);
            }
            if t.contains("AiEcho|")
                && let Some(f) = &mut self.feedback
            {
                f.awaiting_echo = false;
            }
            if t.contains("AiBusy|") {
                self.running = false;
                self.ready = true;
                if let Some(w) = self.pending.take() {
                    let _ = w.reply.send(error("User is editing a command"));
                }
            }
            if let Some((_, rest)) = t.split_once("AiCmd|") {
                let fields: Vec<_> = rest.splitn(4, '|').collect();
                if fields.len() == 4 {
                    self.initialized = true;
                    self.cwd = fields[3].into();
                    self.changed_dir = Some(self.cwd.clone());
                    if !self.running || fields[1].parse::<u64>() == Ok(self.id) {
                        self.ready = true;
                        self.running = false;
                        self.exit = fields[2].parse().ok();
                    }
                }
            }
        }
        if self.feedback.as_ref().is_some_and(|f| {
            let elapsed = f.start.elapsed();
            elapsed
                >= Duration::from_millis(if f.wait_for_prompt {
                    4000
                } else if f.awaiting_echo {
                    2000
                } else {
                    900
                })
                || ((!f.wait_for_prompt || self.ready)
                    && !f.awaiting_echo
                    && (f.info.get("sent").is_none() || self.last_output >= f.start)
                    && elapsed >= Duration::from_millis(180)
                    && self.last_output.elapsed() >= Duration::from_millis(75))
        }) && let Some(f) = self.feedback.take()
        {
            let mut snapshot = self.snapshot();
            snapshot["input"] = f.info;
            if f.awaiting_echo {
                snapshot["input"]["warning"] =
                    json!("Echo not confirmed; inspect shell_screen before retrying");
            }
            let _ = f.reply.send(snapshot);
        }
        if let Some(mut wait) = self.pending.take() {
            let complete = self.ready && (wait.was_busy || wait.revision.is_none());
            let expired = Instant::now() >= wait.deadline;
            let changed = !complete
                && wait.inspect
                && wait
                    .revision
                    .as_ref()
                    .is_some_and(|old| revision(&self.screen()) != *old);
            wait.inspect = false;
            if expired
                || changed
                || (complete && self.last_output.elapsed() >= Duration::from_millis(45))
            {
                let mut result = self.snapshot();
                result["event"] = json!(if complete {
                    "completed"
                } else if changed {
                    "changed"
                } else {
                    "timeout"
                });
                let _ = wait.reply.send(result);
            } else {
                self.pending = Some(wait);
            }
        }
        true
    }
}
pub struct Panel {
    pub hwnd: HWND,
    pub directory: PathBuf,
    console: Option<Console>,
    loading: Option<mpsc::Receiver<anyhow::Result<Shell>>>,
    size: Size,
    position: (i32, i32),
    pixels: (u32, u32),
    renderer: Option<Renderer>,
    dirty: bool,
    status: String,
    queued: Option<usize>,
    startup_text: Vec<u16>,
}
impl Panel {
    pub fn prefill(&mut self, kind: usize) {
        if !self.startup_text.is_empty() {
            return;
        }
        if self.loading.is_some()
            || self
                .console
                .as_ref()
                .is_some_and(|c| c.ready || !c.initialized)
        {
            self.queued = Some(kind);
        }
    }
    pub fn take_selection(&mut self) -> Option<usize> {
        self.console.as_mut()?.selected.take()
    }
    pub fn update_directory(&mut self) -> bool {
        if let Some(path) = self.take_changed_dir().map(PathBuf::from)
            && path.is_absolute()
            && path != self.directory
        {
            self.directory = path;
            return true;
        }
        false
    }
    fn take_changed_dir(&mut self) -> Option<String> {
        self.console.as_mut()?.changed_dir.take()
    }
    pub fn new(
        parent: HWND,
        instance: HINSTANCE,
        cmd: portable_pty::CommandBuilder,
    ) -> anyhow::Result<Self> {
        let cls = wide("AicmdPane");
        let hwnd = unsafe {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(window),
                hInstance: instance,
                lpszClassName: cls.as_ptr(),
                hCursor: LoadCursorW(null_mut(), IDC_IBEAM),
                ..Default::default()
            });
            crate::child_window(parent, instance, &cls, 0)
        };
        anyhow::ensure!(!hwnd.is_null(), "Pane creation failed");
        Ok(Self::start(hwnd, cmd))
    }
    fn start(hwnd: HWND, cmd: portable_pty::CommandBuilder) -> Self {
        let directory = cmd.get_cwd().map(PathBuf::from).unwrap_or_default();
        let (tx, rx) = mpsc::channel();
        let worker = thread::Builder::new().spawn(move || {
            let _ = tx.send(Shell::start(cmd, Size(80, 30)));
            wake();
        });
        let (loading, status) = match worker {
            Ok(_) => (Some(rx), "Starting…".into()),
            Err(e) => (None, e.to_string()),
        };
        Self {
            hwnd,
            directory,
            console: None,
            loading,
            queued: None,
            size: Size(80, 30),
            position: (0, 0),
            pixels: (1, 1),
            renderer: None,
            dirty: true,
            status,
            startup_text: Vec::new(),
        }
    }
    // Keep the two visible Direct2D targets alive across tab changes.
    // The PTY, terminal grid and selection always stay with their tab.
    pub fn transfer_view(&mut self, next: &mut Self) {
        std::mem::swap(&mut self.hwnd, &mut next.hwnd);
        std::mem::swap(&mut self.renderer, &mut next.renderer);
        std::mem::swap(&mut self.position, &mut next.position);
        std::mem::swap(&mut self.pixels, &mut next.pixels);
        next.dirty = true;
    }
    pub fn layout(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let w = w.max(1);
        let h = h.max(1);
        // Switching between equal splits reuses the already positioned HWND.
        // The incoming tab's PTY and grid can still need resizing below.
        let resized = self.pixels != (w as u32, h as u32);
        unsafe {
            if resized || self.position != (x, y) {
                MoveWindow(self.hwnd, x, y, w, h, 1);
                self.position = (x, y);
            }
            if GetWindowLongW(self.hwnd, GWL_STYLE) as u32 & WS_VISIBLE == 0 {
                ShowWindow(self.hwnd, SW_SHOWNA);
            }
        }
        if resized {
            self.pixels = (w as u32, h as u32);
            if let Some(r) = &self.renderer
                && r.resize(w as u32, h as u32).is_err()
            {
                self.renderer = None;
            }
        }
        let next = Size(
            ((w - 2 * PAD) / CW).clamp(2, 600) as u16,
            ((h - 2 * PAD) / CH).clamp(1, 300) as u16,
        );
        if self.size != next {
            self.size = next;
            if let Some(c) = &mut self.console {
                c.term.resize(self.size);
                c.shell.resize(self.size);
            }
        }
        self.dirty = true;
    }
    pub fn request(&mut self, req: Value, reply: Reply, dir: &Path) {
        if let Some(c) = &mut self.console {
            self.dirty = true;
            c.request(req, reply, dir)
        } else {
            let _ = reply.send(error("Shell unavailable"));
        }
    }
    pub fn poll(&mut self, visible: bool) -> Option<Instant> {
        if let Some(rx) = &self.loading
            && let Ok(result) = rx.try_recv()
        {
            self.loading = None;
            self.dirty = true;
            match result {
                Ok(s) => {
                    s.resize(self.size);
                    self.console = Some(Console::new(s, self.size));
                }
                Err(e) => self.status = e.to_string(),
            }
        }
        if visible
            && self.dirty
            && let Some(w) = self.console.as_mut().and_then(|c| c.pending.as_mut())
        {
            w.inspect = true;
        }
        if let Some(c) = &mut self.console
            && !c.poll(&mut self.dirty)
        {
            self.console = None;
            self.status = "Process exited".into();
            self.dirty = true;
        }
        if let Some(c) = &mut self.console
            && c.ready
            && let Some(kind) = self.queued.take()
            && !c.term.mode().contains(TermMode::ALT_SCREEN)
        {
            c.send(["\x1b[20~", "\x1b[21~", "\x1b[23~", "\x1b[24~"][kind]);
        }
        if let Some(c) = &mut self.console
            && c.initialized
            && !self.startup_text.is_empty()
        {
            for ch in self.startup_text.drain(..) {
                c.char(ch);
            }
        }
        if visible && self.dirty {
            self.paint();
            self.dirty = false;
        }
        let c = self.console.as_ref()?;
        let feedback = c
            .feedback
            .as_ref()
            .map(|_| Instant::now() + Duration::from_millis(40));
        let pending = c.pending.as_ref().map(|w| {
            if c.ready && (w.was_busy || w.revision.is_none()) {
                w.deadline.min(c.last_output + Duration::from_millis(45))
            } else {
                w.deadline
            }
        });
        let retry =
            (!c.pending_input.is_empty()).then(|| Instant::now() + Duration::from_millis(10));
        [
            retry,
            feedback,
            pending,
            c.parser.sync_timeout().sync_timeout(),
        ]
        .into_iter()
        .flatten()
        .min()
    }
    fn paint(&mut self) {
        if let Some(c) = &self.console {
            if self.renderer.is_none() {
                self.renderer = Renderer::new(self.hwnd, self.pixels.0, self.pixels.1).ok();
            }
            if let Some(r) = &mut self.renderer {
                if r.paint(&c.term, unsafe { GetFocus() == self.hwnd }).is_ok() {
                    return;
                }
                self.renderer = None;
            }
            self.status = "Direct2D unavailable".into();
        }
        unsafe {
            let dc = GetDC(self.hwnd);
            let mut rect = RECT::default();
            GetClientRect(self.hwnd, &mut rect);
            FillRect(dc, &rect, GetStockObject(BLACK_BRUSH) as _);
            SetTextColor(dc, 0xffffff);
            SetBkMode(dc, TRANSPARENT as _);
            DrawTextW(
                dc,
                wide(&self.status).as_mut_ptr(),
                -1,
                &mut rect,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
            ReleaseDC(self.hwnd, dc);
        }
    }
    pub fn wheel_at(&mut self, mut pt: POINT, delta: i32) -> bool {
        let mut bounds = RECT::default();
        unsafe {
            if ScreenToClient(self.hwnd, &mut pt) == 0
                || GetClientRect(self.hwnd, &mut bounds) == 0
                || pt.x < 0
                || pt.y < 0
                || pt.x >= bounds.right
                || pt.y >= bounds.bottom
            {
                return false;
            }
        }
        if let Some(c) = &mut self.console {
            c.wheel(delta, pt.x, pt.y);
            self.dirty = true;
        }
        true
    }
    pub fn input(&mut self, msg: &MSG) -> bool {
        if msg.hwnd != self.hwnd {
            return false;
        }
        if msg.message == WM_APP + 7 {
            self.dirty = true;
            return true;
        }
        if let Some(c) = &mut self.console {
            let x = msg.lParam as i16 as i32 - PAD;
            let y = (msg.lParam >> 16) as i16 as i32 - PAD;
            let point = Point::new(
                Line(
                    (y / CH).clamp(0, self.size.1 as i32 - 1)
                        - c.term.grid().display_offset() as i32,
                ),
                Column((x / CW).clamp(0, self.size.0 as i32 - 1) as usize),
            );
            match msg.message {
                WM_LBUTTONDOWN => {
                    unsafe {
                        SetFocus(self.hwnd);
                        SetCapture(self.hwnd);
                    }
                    c.term.selection =
                        Some(Selection::new(SelectionType::Simple, point, Side::Left));
                    self.dirty = true;
                    return true;
                }
                WM_MOUSEMOVE if unsafe { GetCapture() == self.hwnd } => {
                    if let Some(s) = &mut c.term.selection {
                        s.update(point, Side::Right);
                        self.dirty = true;
                    }
                    return true;
                }
                WM_LBUTTONUP => {
                    unsafe {
                        ReleaseCapture();
                    }
                    return true;
                }
                _ => {}
            }
        }
        self.key(msg)
    }

    pub fn key(&mut self, msg: &MSG) -> bool {
        if msg.hwnd != self.hwnd {
            return false;
        }
        if !matches!(msg.message, WM_CHAR | WM_IME_CHAR | WM_KEYDOWN) {
            return false;
        }
        if self.loading.is_some() || self.console.as_ref().is_some_and(|c| !c.initialized) {
            // Keep the draft, but never replay a delayed submission or shortcut.
            match (msg.message, msg.wParam as u16) {
                (WM_CHAR | WM_IME_CHAR, ch) if ch >= 32 && ch != 127 => {
                    self.queued = None;
                    self.startup_text.push(ch);
                    return true;
                }
                (WM_CHAR | WM_IME_CHAR, 8) | (WM_KEYDOWN, VK_BACK) => {
                    if let Some(0xdc00..=0xdfff) = self.startup_text.pop()
                        && matches!(self.startup_text.last(), Some(0xd800..=0xdbff))
                    {
                        self.startup_text.pop();
                    }
                    return true;
                }
                (WM_CHAR, 3) | (WM_KEYDOWN, VK_ESCAPE) => {
                    self.startup_text.clear();
                    self.queued = None;
                    return true;
                }
                _ => return matches!(msg.message, WM_CHAR | WM_IME_CHAR),
            }
        }
        let Some(c) = &mut self.console else {
            return false;
        };
        self.dirty = true;
        // Consume the key before TranslateMessage can turn it into an interrupt.
        // Also handle Ctrl+C delivered directly as a character.
        let copy_key = msg.message == WM_KEYDOWN
            && msg.wParam == VK_C as usize
            && unsafe { GetKeyState(VK_CONTROL as i32) < 0 };
        if copy_key || (matches!(msg.message, WM_CHAR | WM_IME_CHAR) && msg.wParam == 3) {
            if msg.lParam & (1 << 30) != 0 {
                return true;
            }
            if let Some(text) = c.term.selection_to_string().filter(|s| !s.is_empty()) {
                if copy(self.hwnd, &text) {
                    c.term.selection = None;
                }
                return true;
            }
            // Forward each press immediately, without a second WM_CHAR from TranslateMessage.
            if !copy_key || unsafe { GetKeyState(VK_SHIFT as i32) >= 0 } {
                c.send("\x03");
            }
            return true;
        }
        match msg.message {
            WM_CHAR | WM_IME_CHAR if msg.wParam == 8 => {
                c.send(backspace(unsafe { GetKeyState(VK_CONTROL as i32) < 0 }))
            }
            WM_CHAR | WM_IME_CHAR => c.char(msg.wParam as u16),
            WM_KEYDOWN => {
                let ctrl = unsafe { GetKeyState(VK_CONTROL as i32) < 0 };
                let shift = unsafe { GetKeyState(VK_SHIFT as i32) < 0 };
                match msg.wParam as u16 {
                    VK_BACK => c.send(backspace(ctrl)),
                    VK_V if ctrl => {
                        if let Some(text) = clipboard(self.hwnd) {
                            if c.term.mode().contains(TermMode::BRACKETED_PASTE) {
                                c.send(&format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', "")))
                            } else {
                                c.send(&text.replace(['\r', '\n'], " "))
                            }
                        }
                    }
                    VK_TAB if shift => c.send("\x1b[Z"),
                    VK_UP => c.send("\x1b[A"),
                    VK_DOWN => c.send("\x1b[B"),
                    VK_LEFT => c.send(if ctrl { "\x1b[1;5D" } else { "\x1b[D" }),
                    VK_RIGHT => c.send(if ctrl { "\x1b[1;5C" } else { "\x1b[C" }),
                    VK_HOME => c.send("\x1b[H"),
                    VK_END => c.send("\x1b[F"),
                    VK_DELETE => c.send("\x1b[3~"),
                    VK_PRIOR => c.send("\x1b[5~"),
                    VK_NEXT => c.send("\x1b[6~"),
                    VK_ESCAPE => c.send("\x1b"),
                    _ => return false,
                }
            }
            _ => return false,
        }
        true
    }
}
struct Clipboard;

impl Clipboard {
    // Clipboard listeners can briefly hold the clipboard after a copy.
    // Bound the UI wait and abandon the request if the contents changed.
    fn open(hwnd: HWND) -> Option<Self> {
        unsafe {
            let sequence = GetClipboardSequenceNumber();
            for attempt in 0..4 {
                if attempt > 0 {
                    thread::sleep(Duration::from_millis(1));
                }
                if OpenClipboard(hwnd) != 0 {
                    let clipboard = Self;
                    return (GetClipboardSequenceNumber() == sequence).then_some(clipboard);
                }
            }
            None
        }
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe {
            CloseClipboard();
        }
    }
}

fn clipboard(hwnd: HWND) -> Option<String> {
    let _clipboard = Clipboard::open(hwnd)?;
    unsafe {
        let h = GetClipboardData(13);
        let mut text = None;
        if !h.is_null() {
            let p = GlobalLock(h) as *const u16;
            if !p.is_null() {
                let units = std::slice::from_raw_parts(p, (GlobalSize(h) / 2).min(65536));
                let len = units.iter().position(|&u| u == 0).unwrap_or(units.len());
                text = Some(String::from_utf16_lossy(&units[..len]));
                GlobalUnlock(h);
            }
        }
        text
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.hwnd);
        }
    }
}
fn copy(hwnd: HWND, s: &str) -> bool {
    let data = wide(s);
    let Some(_clipboard) = Clipboard::open(hwnd) else {
        return false;
    };
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, data.len() * 2);
        if h.is_null() {
            return false;
        }
        let p = GlobalLock(h).cast::<u16>();
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
            GlobalUnlock(h);
            if EmptyClipboard() != 0 && !SetClipboardData(13, h).is_null() {
                return true;
            }
        }
        GlobalFree(h);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{agent::Session, mcp};
    pub(super) fn pump(c: &mut Console, done: impl Fn(&Console) -> bool) {
        let start = Instant::now();
        while !done(c) {
            assert!(
                c.poll(&mut false) && start.elapsed() < Duration::from_secs(9),
                "{}",
                c.snapshot()
            );
            thread::sleep(Duration::from_millis(10));
        }
    }
    pub(super) fn start(s: &Session) -> Console {
        let size = Size(88, 25);
        let mut c = Console::new(Shell::start(s.shell().unwrap(), size).unwrap(), size);
        pump(&mut c, |c| c.ready);
        c
    }
    pub(super) fn run(c: &mut Console, s: &Session, command: &str) -> Value {
        let (tx, rx) = mpsc::channel();
        c.request(
            json!({"name":"shell_run","arguments":{"command":command}}),
            tx,
            &s.dir,
        );
        pump(c, |c| c.pending.is_none());
        let result = rx.recv().unwrap();
        eprintln!("{result}");
        result
    }
    #[test]
    fn launcher_wheel_recovers_lines_above_fixed_prompt() {
        let session = Session::new().unwrap();
        let size = Size(88, 25);
        let mut c = Console::new(
            Shell::start(session.launcher(crate::TabKind::Shell).unwrap(), size).unwrap(),
            size,
        );
        pump(&mut c, |c| c.ready);
        // Inline agents scroll the top region while keeping the prompt fixed.
        c.send("$e=[char]27; [Console]::Write(\"$e[2J$e[1;20r$e[1;1H\"); 1..40 | ForEach-Object { [Console]::WriteLine(\"row-$_\") }; [Console]::Write(\"$e[r$e[22;1Hdraft\")\r");
        pump(&mut c, |c| c.ready && c.screen()["lines"][21] == "draft");
        let bottom = c.screen()["lines"].clone();
        assert_eq!(bottom[0], "row-22");
        c.wheel(120, PAD, PAD);
        assert_eq!(c.screen()["lines"][0], "row-19");
        c.wheel(-120, PAD, PAD);
        assert_eq!(c.screen()["lines"], bottom);
    }
    #[test]
    fn wheel_preserves_draft_and_never_sends_arrows() {
        let s = Session::new().unwrap();
        let mut c = start(&s);
        let (tx, rx) = mpsc::sync_channel(10);
        c.shell.input = tx;
        c.parser
            .advance(&mut c.term, "output\r\n".repeat(40).as_bytes());
        c.wheel(60, PAD, PAD);
        assert_eq!(c.term.grid().display_offset(), 0);
        c.wheel(60, PAD, PAD);
        assert_eq!(c.term.grid().display_offset(), 3);
        c.wheel(-120, PAD, PAD);
        assert_eq!(c.term.grid().display_offset(), 0);
        c.parser.advance(&mut c.term, b"\x1b[?1049h");
        assert!(c.term.mode().contains(TermMode::ALT_SCREEN));
        c.wheel(120, PAD, PAD);
        c.wheel(-120, PAD, PAD);
        assert!(rx.try_recv().is_err());
        c.parser.advance(&mut c.term, b"\x1b[?1000h\x1b[?1006h");
        c.wheel(120, PAD + CW, PAD + CH);
        c.wheel(-120, PAD + CW, PAD + CH);
        assert_eq!(rx.try_recv().unwrap(), b"\x1b[<64;2;2M");
        assert_eq!(rx.try_recv().unwrap(), b"\x1b[<65;2;2M");
    }
    #[test]
    fn interrupted_update_releases_launcher_prompt() {
        let session = Session::new().unwrap();
        let mut c = start(&session);
        c.ready = false;
        c.parser.advance(
            &mut c.term,
            b"\x1b[?2026h\x1b]0;AiLauncherReady|9\x07PS recovered>",
        );
        let deadline = c.parser.sync_timeout().sync_timeout().unwrap();
        assert!(!c.ready);
        thread::sleep(
            deadline.saturating_duration_since(Instant::now()) + Duration::from_millis(10),
        );
        let mut dirty = false;
        assert!(c.poll(&mut dirty));
        assert!(c.ready && dirty);
        assert!(c.screen()["lines"].to_string().contains("PS recovered>"));
        assert!(c.parser.sync_timeout().sync_timeout().is_none());
    }
    #[test]
    fn color_queries_do_not_inject_keys_into_conpty() {
        let (input, rx) = mpsc::sync_channel(8);
        let (titles, _) = mpsc::channel();
        let mut term = Term::new(Config::default(), &Size(80, 24), Events { input, titles });
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, b"\x1b]10;?\x07\x1b]11;?\x07\x1b[6n");
        assert_eq!(rx.try_recv().unwrap(), b"\x1b[1;1R");
        assert!(rx.try_recv().is_err());
    }
    #[test]
    fn launcher_edits_only_untouched_commands() {
        let session = Session::new().unwrap();
        let size = Size(160, 24);
        let mut c = Console::new(
            Shell::start(session.launcher(crate::TabKind::Shell).unwrap(), size).unwrap(),
            size,
        );
        pump(&mut c, |c| c.ready);
        for (index, (key, expected)) in [
            (
                "\x1b[20~",
                "codex --dangerously-bypass-approvals-and-sandbox",
            ),
            ("\x1b[21~", "claude --dangerously-skip-permissions"),
            ("\x1b[23~", "opencode --auto"),
            ("\x1b[24~", "pi -a --extension"),
        ]
        .into_iter()
        .enumerate()
        {
            c.send(key);
            pump(&mut c, |c| {
                c.selected == Some(index)
                    && c.snapshot()["output"].as_str().unwrap().contains(expected)
            });
        }
        c.send(" draft");
        c.send("\x1b[20~");
        c.send("!");
        pump(&mut c, |c| {
            c.snapshot()["output"].as_str().unwrap().contains("draft!")
        });
        assert_eq!(c.selected, Some(3));
    }
    #[test]
    fn persistent_shell() {
        let s = Session::new().unwrap();
        let mut c = start(&s);
        let r = run(&mut c, &s, "Set-Location src; '한글' + (6 * 7)");
        assert!(r["output"].as_str().unwrap().contains("한글42"), "{r}");
        assert_eq!(r["exit"], 0);
        let r = run(&mut c, &s, "cmd /c exit 7");
        assert_eq!(r["exit"], 7);
        assert!(r["cwd"].as_str().unwrap().ends_with("src"));
        c.send("draft");
        let r = run(&mut c, &s, "echo bad");
        assert!(r.get("error").is_some());
        assert!(c.snapshot()["output"].as_str().unwrap().contains("draft"));
    }
    #[test]
    fn pipe_roundtrip() {
        let s = Session::new().unwrap();
        let b = mcp::Bridge::new(&s.pipe, s.token.clone()).unwrap();
        for id in 1..4 {
            let name = s.pipe.clone();
            let token = s.token.clone();
            let client =
                thread::spawn(move || mcp::call(&name, &token, &json!({"id":id})).unwrap());
            let (q, r) = b.requests.recv_timeout(Duration::from_secs(3)).unwrap();
            r.send(q).unwrap();
            assert_eq!(client.join().unwrap()["id"], id);
        }
    }
}

#[cfg(test)]
mod tab_tests {
    use super::*;
    use crate::App;
    fn until(app: &mut App, check: impl Fn(&App) -> bool) {
        let at = Instant::now();
        while !check(app) {
            assert!(at.elapsed() < Duration::from_secs(10));
            app.tick();
            thread::sleep(Duration::from_millis(8));
        }
    }
    #[test]
    fn two_tabs_keep_independent_shells() {
        fn shell(t: &crate::Tab) -> &Panel {
            let crate::Workspace::Shell(panel) = &t.workspace else {
                panic!("expected Shell")
            };
            panel
        }

        let mut app = App::for_test();
        let h = app.h;
        app.open(crate::TabKind::Shell, crate::startup_kind(None))
            .unwrap();
        app.tabs[0].ratio = 400;
        assert!(app.shortcut(VK_T, true));
        assert_eq!(app.tabs.len(), 2);
        assert_eq!(app.active, 1);
        for tab in &app.tabs {
            assert_eq!(tab.selection, crate::POWERSHELL);
            assert!(tab.agent.queued.is_none());
        }
        until(&mut app, |a| {
            a.tabs.iter().all(|t| {
                shell(t).console.as_ref().is_some_and(|c| c.ready)
                    && t.agent.console.as_ref().is_some_and(|c| c.ready)
            })
        });
        // A background tab follows its own launcher, independent of the active tab.
        let original = app.tabs[1].folder().into_owned();
        let dir = app.tabs[0]
            .connection
            .as_ref()
            .unwrap()
            .1
            .dir
            .join("한글 작업");
        std::fs::create_dir(&dir).unwrap();
        let path = dir.to_string_lossy().replace('\'', "''");
        app.tabs[0]
            .agent
            .console
            .as_mut()
            .unwrap()
            .send(&format!("Push-Location -LiteralPath '{path}'\r"));
        until(&mut app, |a| a.tabs[0].folder() == "한글 작업");
        assert_eq!(app.tabs[1].folder(), original);
        app.tabs[0]
            .agent
            .console
            .as_mut()
            .unwrap()
            .send("Pop-Location\r");
        until(&mut app, |a| a.tabs[0].folder() == original);
        // Save two independent working directories and re-create both shells.
        let state = crate::agent::Session::new().unwrap();
        let restored_dir = state.dir.join("오른쪽 작업");
        std::fs::create_dir(&restored_dir).unwrap();
        let escaped = restored_dir.to_string_lossy().replace('\'', "''");
        app.tabs[0]
            .agent
            .console
            .as_mut()
            .unwrap()
            .send(&format!("Set-Location -LiteralPath '{escaped}'\r"));
        let crate::Workspace::Shell(left) = &mut app.tabs[0].workspace else {
            panic!()
        };
        left.console.as_mut().unwrap().send("cd src\r");
        let src = std::env::current_dir().unwrap().join("src");
        until(&mut app, |a| {
            a.tabs[0].agent.directory == restored_dir && shell(&a.tabs[0]).directory == src
        });
        app.select(0);
        let mut store = crate::restore::Store::test_store(&state.dir);
        store.save(&app, true).unwrap();
        std::fs::remove_dir(dir).unwrap();
        app.tabs.clear();
        store.load().unwrap().unwrap().apply(&mut app).unwrap();
        assert_eq!(app.active, 0);
        assert_eq!(app.tabs.len(), 2);
        assert_eq!(app.tabs[0].folder(), "오른쪽 작업");
        assert_eq!(app.tabs[1].folder(), original);
        until(&mut app, |a| {
            a.tabs.iter().all(|t| {
                shell(t).console.as_ref().is_some_and(|c| c.ready)
                    && t.agent.console.as_ref().is_some_and(|c| c.ready)
            })
        });
        assert_eq!(
            shell(&app.tabs[0]).console.as_ref().unwrap().cwd,
            src.to_string_lossy()
        );
        assert_eq!(app.tabs[0].agent.directory, restored_dir);
        std::fs::remove_file(state.dir.join("session.json")).unwrap();
        let mut replies = Vec::new();
        for (i, t) in app.tabs.iter_mut().enumerate() {
            let (tx, rx) = mpsc::channel();
            let crate::Workspace::Shell(left) = &mut t.workspace else {
                panic!()
            };
            left.request(json!({"name":"shell_run","arguments":{"command":format!("$localValue = {}; $localValue",i+100)}}),tx,&t.connection.as_ref().unwrap().1.dir);
            replies.push(rx);
        }
        until(&mut app, |a| {
            a.tabs
                .iter()
                .all(|t| shell(t).console.as_ref().unwrap().pending.is_none())
        });
        for (i, rx) in replies.into_iter().enumerate() {
            let value = rx.recv_timeout(Duration::from_secs(1)).unwrap();
            assert!(
                value["output"]
                    .as_str()
                    .unwrap()
                    .starts_with(&(i + 100).to_string()),
                "{value}"
            );
        }
        app.select(1);
        // A synchronous commit can arrive inside the new-tab popup, after
        // App::handle has drained its queue but before the HWND is reused.
        let old_agent = app.tabs[1].agent.hwnd;
        SENT_CHARS.with_borrow_mut(|chars| {
            chars.push(MSG {
                hwnd: old_agent,
                message: WM_IME_CHAR,
                wParam: '봄' as usize,
                ..Default::default()
            })
        });
        app.select(0);
        app.handle(&MSG {
            hwnd: app.tabs[0].agent.hwnd,
            message: WM_CHAR,
            wParam: '꽃' as usize,
            ..Default::default()
        });
        let draft =
            |tab: &crate::Tab| tab.agent.console.as_ref().unwrap().screen()["lines"].to_string();
        until(&mut app, |a| draft(&a.tabs[0]).contains('꽃'));
        assert!(
            !draft(&app.tabs[0]).contains('봄'),
            "IME text crossed into the new tab"
        );
        until(&mut app, |a| draft(&a.tabs[1]).contains('봄'));
        let mut durations = vec![];
        for i in 0..100 {
            let start = Instant::now();
            app.select(i % 2);
            app.tick();
            durations.push(start.elapsed());
            let tab = &app.tabs[app.active];
            let (agent, shell) = (&tab.agent, shell(tab));
            let mut left = RECT::default();
            let mut right = RECT::default();
            unsafe {
                assert_ne!(GetWindowRect(shell.hwnd, &mut left), 0);
                assert_ne!(GetWindowRect(agent.hwnd, &mut right), 0);
            }
            assert!(left.right < right.left);
            assert!(right.top > left.top);
            assert!(agent.renderer.is_some() && shell.renderer.is_some());
        }
        durations.sort();
        eprintln!("Hidden tab switch p95 {:?}", durations[94]);
        app.close(1);
        assert_eq!(app.tabs[0].ratio, 400);
        let t = &mut app.tabs[0];
        let crate::Workspace::Shell(left) = &mut t.workspace else {
            panic!()
        };
        let r = super::tests::run(
            left.console.as_mut().unwrap(),
            &t.connection.as_ref().unwrap().1,
            "$localValue + 23",
        );
        assert!(r["output"].as_str().unwrap().starts_with("123"));
        drop(app);
        for _ in 0..100 {
            if std::fs::remove_dir(&restored_dir).is_ok() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        unsafe {
            DestroyWindow(h);
        }
    }
}
