#![windows_subsystem = "windows"]
mod agent;
mod browser;
mod browser_mcp;
mod job;
mod mcp;
mod panel;
mod render;
mod shell;
use agent::{NAMES, Session};
use browser::Browser;
use panel::Panel;
use std::{
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
static ROOT: AtomicUsize = AtomicUsize::new(0);
static QUEUED: AtomicBool = AtomicBool::new(false);
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn wake() {
    let h = ROOT.load(Ordering::Relaxed);
    if h != 0 && !QUEUED.swap(true, Ordering::AcqRel) {
        unsafe {
            if PostMessageW(h as HWND, WM_APP, 0, 0) == 0 {
                QUEUED.store(false, Ordering::Release);
            }
        }
    }
}
unsafe extern "system" fn window(h: HWND, m: u32, w: usize, l: isize) -> isize {
    unsafe {
        match m {
            // Popup menus and window drags dispatch messages outside App::handle.
            // The outer loop drains output on return from either modal loop.
            WM_APP => {
                QUEUED.store(false, Ordering::Release);
                0
            }
            WM_SIZE => {
                PostMessageW(h, WM_APP + 1, 0, 0);
                0
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                BeginPaint(h, &mut ps);
                EndPaint(h, &ps);
                PostMessageW(h, WM_APP + 2, 0, 0);
                0
            }
            WM_CTLCOLOREDIT => {
                let dc = w as HDC;
                SetTextColor(dc, 0xf6eee4);
                SetBkColor(dc, 0x362b21);
                SetDCBrushColor(dc, 0x362b21);
                GetStockObject(DC_BRUSH) as isize
            }
            WM_ERASEBKGND => 1,
            WM_SETFOCUS => {
                PostMessageW(h, WM_APP + 3, 0, 0);
                0
            }
            WM_CLOSE => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(h, m, w, l),
        }
    }
}
struct Tab {
    panes: Vec<Panel>,
    browser: Option<Browser>,
    bridge: mcp::Bridge,
    session: Session,
    ratio: i32,
    focus: usize,
    kind: usize,
}
const LAUNCH_LABELS: [&str; 4] = ["Codex", "Claude", "OPCode", "Pi"];
const POWERSHELL: usize = LAUNCH_LABELS.len();

fn startup_kind(arg: Option<&str>) -> usize {
    arg.and_then(|s| NAMES.iter().position(|name| name.eq_ignore_ascii_case(s)))
        .unwrap_or(POWERSHELL)
}
fn installed(i: usize) -> bool {
    static AVAILABLE: std::sync::OnceLock<[bool; 4]> = std::sync::OnceLock::new();
    AVAILABLE.get_or_init(|| std::array::from_fn(|n| agent::find(NAMES[n]).is_some()))[i]
}
struct Launcher {
    buttons: [RECT; 4],
    bottom: i32,
}
impl Launcher {
    fn new(left: i32, right: i32) -> Self {
        let width = (right - left).max(1);
        let cols = if width >= 288 {
            4
        } else if width >= 144 {
            2
        } else {
            1
        };
        let buttons = std::array::from_fn(|i| {
            let col = i as i32 % cols;
            let top = 38 + 30 * (i as i32 / cols);
            RECT {
                left: left + width * col / cols + 3,
                right: left + width * (col + 1) / cols - 3,
                top,
                bottom: top + 26,
            }
        });
        Self {
            buttons,
            bottom: 38 + 30 * (4 / cols),
        }
    }
    fn hit(&self, x: i32, y: i32) -> Option<usize> {
        self.buttons
            .iter()
            .position(|r| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
    }
}
struct App {
    h: HWND,
    inst: HINSTANCE,
    tabs: Vec<Tab>,
    active: usize,
    drag: bool,
    timer: Option<std::time::Instant>,
}
fn fill(dc: HDC, r: RECT, rgb: u32) {
    unsafe {
        let b = CreateSolidBrush(rgb);
        FillRect(dc, &r, b);
        DeleteObject(b);
    }
}
fn label(dc: HDC, text: &str, mut rect: RECT, color: u32) {
    unsafe {
        SetTextColor(dc, color);
        DrawTextW(
            dc,
            wide(text).as_mut_ptr(),
            -1,
            &mut rect,
            DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
    }
}
impl App {
    fn rect(&self) -> RECT {
        let mut r = RECT::default();
        unsafe {
            GetClientRect(self.h, &mut r);
        }
        r
    }
    fn strip(&self) -> (usize, i32) {
        let width = (self.rect().right - 40).max(90);
        let n = (width / 90).min(self.tabs.len() as i32).max(1);
        (
            (self.active + 1).saturating_sub(n as usize),
            (width / n).min(178),
        )
    }
    fn draw(&self) {
        let r = self.rect();
        let (first, w) = self.strip();
        unsafe {
            let dc = GetDC(self.h);
            SetBkMode(dc, TRANSPARENT as _);
            let old = SelectObject(dc, GetStockObject(DEFAULT_GUI_FONT));
            fill(dc, RECT { bottom: 34, ..r }, 0x17110e);
            let split = r.right * self.tabs[self.active].ratio / 1000;
            let bar = Launcher::new(split + 3, r.right);
            fill(
                dc,
                RECT {
                    left: split + 3,
                    top: 34,
                    right: r.right,
                    bottom: bar.bottom,
                },
                0x1e1510,
            );
            for (i, mut button) in bar.buttons.into_iter().enumerate() {
                let active = self.tabs[self.active].kind == i;
                fill(dc, button, if active { 0x433c1c } else { 0x362b21 });
                SetTextColor(
                    dc,
                    if !installed(i) {
                        0x8d8073
                    } else if active {
                        0xc1e76e
                    } else {
                        0xf6eee4
                    },
                );
                DrawTextW(
                    dc,
                    wide(LAUNCH_LABELS[i]).as_mut_ptr(),
                    -1,
                    &mut button,
                    DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
                );
            }
            fill(
                dc,
                RECT {
                    left: split - 3,
                    right: split + 3,
                    top: 34,
                    ..r
                },
                if self.drag { 0xc1e76e } else { 0x362b21 },
            );
            if let Some(b) = &self.tabs[self.active].browser {
                b.draw(dc, split - 3);
            }
            let mut x = 0;
            let cwd = std::env::current_dir().unwrap_or_default();
            let folder = cwd.file_name().unwrap_or_default().to_string_lossy();
            for (i, t) in self.tabs.iter().enumerate().skip(first) {
                if x + w > r.right - 36 {
                    break;
                }
                let rect = RECT {
                    left: x + 1,
                    top: 0,
                    right: x + w - 1,
                    bottom: 34,
                };
                let selected = i == self.active;
                fill(dc, rect, if selected { 0x2f241a } else { 0x211912 });
                if selected {
                    fill(dc, RECT { bottom: 2, ..rect }, 0xc1e76e);
                }
                let title = if let Some(b) = &t.browser {
                    b.tab_title(dc, x)
                } else {
                    format!(">_  {} · {}", NAMES[t.kind], folder)
                };
                label(
                    dc,
                    &title,
                    RECT {
                        left: x + if t.browser.is_some() { 30 } else { 11 },
                        right: x + w - 23,
                        ..rect
                    },
                    if selected { 0xf6eee4 } else { 0xbbab99 },
                );
                label(
                    dc,
                    "×",
                    RECT {
                        left: x + w - 19,
                        ..rect
                    },
                    0xbba795,
                );
                x += w;
            }
            label(
                dc,
                "＋",
                RECT {
                    left: x + 10,
                    top: 0,
                    right: x + 38,
                    bottom: 34,
                },
                0xc1e76e,
            );
            SelectObject(dc, old);
            ReleaseDC(self.h, dc);
        }
    }
    fn layout(&mut self) {
        let r = self.rect();
        if r.right < 10 || r.bottom < 36 {
            return;
        }
        let t = &mut self.tabs[self.active];
        let split = r.right * t.ratio / 1000;
        let top = Launcher::new(split + 3, r.right).bottom;
        if let Some(b) = &mut t.browser {
            b.layout(split - 3, r.bottom);
        } else {
            t.panes[1].layout(0, 34, split - 3, r.bottom - 34);
        }
        t.panes[0].layout(split + 3, top, r.right - split - 3, r.bottom - top);
        self.draw();
    }
    fn focus(&self) {
        let t = &self.tabs[self.active];
        unsafe {
            if t.focus == 1
                && let Some(b) = &t.browser
            {
                b.focus();
            } else {
                SetFocus(t.panes[t.focus].hwnd);
            }
        }
    }
    fn select(&mut self, i: usize) {
        if let Ok([old, new]) = self.tabs.get_disjoint_mut([self.active, i]) {
            if let Some(b) = &mut old.browser {
                b.hide();
            } else if new.browser.is_some() {
                unsafe {
                    ShowWindow(old.panes[1].hwnd, SW_HIDE);
                }
            }
            for (before, after) in old.panes.iter_mut().zip(&mut new.panes) {
                before.transfer_view(after);
            }
        }
        self.active = i;
        self.layout();
        self.focus();
    }
    fn add(&mut self, kind: usize) -> anyhow::Result<()> {
        self.open(kind, false)
    }
    fn open(&mut self, kind: usize, web: bool) -> anyhow::Result<()> {
        let session = Session::new()?;
        let bridge = mcp::Bridge::new(&session.pipe, session.token.clone())?;
        let (mut panes, browser) = if web {
            let env = self
                .tabs
                .iter()
                .find_map(|t| t.browser.as_ref()?.environment());
            let b = Browser::new(self.h, self.inst, env)?;
            (
                vec![Panel::new(self.h, self.inst, session.browser_command()?)?],
                Some(b),
            )
        } else {
            (
                vec![
                    Panel::new(self.h, self.inst, session.command(true)?)?,
                    Panel::new(self.h, self.inst, session.command(false)?)?,
                ],
                None,
            )
        };
        if kind != POWERSHELL {
            panes[0].prefill(kind);
        }
        self.tabs.push(Tab {
            panes,
            browser,
            bridge,
            session,
            ratio: if web { 700 } else { 500 },
            focus: usize::from(web),
            kind,
        });
        self.select(self.tabs.len() - 1);
        Ok(())
    }
    fn prefill_here(&mut self, kind: usize) {
        let tab = &mut self.tabs[self.active];
        tab.panes[0].prefill(kind);
        tab.focus = 0;
        self.focus();
    }
    fn close(&mut self, i: usize) {
        if self.tabs.len() == 1 {
            unsafe {
                PostQuitMessage(0);
            }
            return;
        }
        if i == self.active {
            self.select(if i > 0 { i - 1 } else { 1 });
        }
        self.tabs.remove(i);
        if i < self.active || self.active == self.tabs.len() {
            self.active -= 1;
        }
        self.layout();
        self.focus();
    }
    fn new_tab(&mut self) {
        if let Err(e) = self.add(POWERSHELL) {
            alert(&e.to_string());
        }
    }
    fn menu(&mut self, x: i32) {
        unsafe {
            let menu = CreatePopupMenu();
            AppendMenuW(menu, MF_STRING, 1, wide("Shell\tCtrl+Shift+T").as_ptr());
            AppendMenuW(menu, MF_STRING, 2, wide("Browser\tCtrl+Shift+B").as_ptr());
            let mut pt = POINT { x, y: 34 };
            ClientToScreen(self.h, &mut pt);
            let id = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY,
                pt.x,
                pt.y,
                0,
                self.h,
                null(),
            );
            DestroyMenu(menu);
            if id > 0
                && let Err(e) = self.open(POWERSHELL, id == 2)
            {
                alert(&e.to_string());
            }
        }
    }
    fn tick(&mut self) {
        let mut pending: Option<std::time::Instant> = None;
        let mut redraw = false;
        for (i, t) in self.tabs.iter_mut().enumerate() {
            for (index, p) in t.panes.iter().enumerate() {
                if unsafe { GetFocus() } == p.hwnd {
                    t.focus = index;
                }
            }
            if let Some(web) = &mut t.browser {
                redraw |= web.poll(&mut t.focus);
            }
            for (req, reply) in t.bridge.requests.try_iter() {
                if let Some(web) = &mut t.browser {
                    web.request(req, reply);
                } else {
                    t.panes[1].request(req, reply, &t.session.dir);
                }
            }
            if let Some(web) = &mut t.browser
                && let Some(at) = web.idle_deadline()
            {
                pending = Some(pending.map_or(at, |prev| prev.min(at)));
            }
            for p in &mut t.panes {
                if let Some(at) = p.poll(i == self.active) {
                    pending = Some(pending.map_or(at, |prev| prev.min(at)));
                }
            }
            if let Some(kind) = t.panes[0].take_selection() {
                t.kind = kind;
                redraw = true;
            }
        }
        if redraw {
            self.draw();
        }
        if pending != self.timer {
            unsafe {
                if let Some(at) = pending {
                    SetTimer(
                        self.h,
                        1,
                        at.saturating_duration_since(std::time::Instant::now())
                            .as_millis()
                            .max(1) as u32,
                        None,
                    );
                } else {
                    KillTimer(self.h, 1);
                }
            }
            self.timer = pending;
        }
    }
    fn shortcut(&mut self, key: u16, shift: bool) -> bool {
        let n = self.tabs.len();
        match key {
            VK_TAB => self.select((self.active + if shift { n - 1 } else { 1 }) % n),
            VK_T if shift => self.new_tab(),
            VK_B if shift => {
                if let Err(e) = self.open(POWERSHELL, true) {
                    alert(&e.to_string());
                }
            }
            VK_W if shift => self.close(self.active),
            _ => return false,
        }
        true
    }
    fn handle(&mut self, msg: &MSG) -> bool {
        let x = msg.lParam as i16 as i32;
        let y = (msg.lParam >> 16) as i16 as i32;
        if msg.message == WM_MOUSEWHEEL {
            let delta = (msg.wParam >> 16) as i16 as i32;
            for pane in &mut self.tabs[self.active].panes {
                if pane.wheel_at(POINT { x, y }, delta) {
                    return true;
                }
            }
            return false;
        }
        if msg.message == browser::SHORTCUT && msg.hwnd == self.h {
            self.shortcut(msg.wParam as u16, msg.lParam != 0);
            return true;
        }
        if let Some(b) = &mut self.tabs[self.active].browser
            && b.handle(msg)
        {
            return true;
        }
        if msg.message == WM_KEYDOWN {
            let ctrl = unsafe { GetKeyState(VK_CONTROL as i32) < 0 };
            let shift = unsafe { GetKeyState(VK_SHIFT as i32) < 0 };
            if ctrl && self.shortcut(msg.wParam as u16, shift) {
                return true;
            }
        }
        if msg.hwnd != self.h {
            return self.tabs[self.active]
                .panes
                .iter_mut()
                .any(|p| p.input(msg));
        }
        match msg.message {
            m if m == WM_APP + 1 => self.layout(),
            m if m == WM_APP + 2 => self.draw(),
            m if m == WM_APP + 3 => self.focus(),
            WM_TIMER => {
                unsafe {
                    KillTimer(self.h, 1);
                }
                self.timer = None;
            }
            WM_LBUTTONDOWN | WM_RBUTTONUP if y < 34 => {
                let (first, w) = self.strip();
                let i = first + (x / w).max(0) as usize;
                if i >= self.tabs.len() || (x / w + 1) * w > self.rect().right - 36 {
                    let plus =
                        ((self.tabs.len() - first) as i32).min((self.rect().right - 36) / w) * w;
                    if (plus..plus + 40).contains(&x) {
                        self.menu(plus);
                    }
                } else if msg.message == WM_RBUTTONUP {
                    return false;
                } else if x % w >= w - 23 {
                    self.close(i);
                } else {
                    self.select(i);
                }
            }
            WM_LBUTTONDOWN | WM_MOUSEMOVE
                if !self.drag
                    && y >= 34
                    && x >= self.rect().right * self.tabs[self.active].ratio / 1000 + 3 =>
            {
                let right = self.rect().right;
                let bar = Launcher::new(right * self.tabs[self.active].ratio / 1000 + 3, right);
                let hit = bar.hit(x, y).filter(|&i| installed(i));
                if msg.message == WM_MOUSEMOVE {
                    unsafe {
                        SetCursor(LoadCursorW(
                            null_mut(),
                            if hit.is_some() { IDC_HAND } else { IDC_ARROW },
                        ));
                    }
                } else if let Some(i) = hit {
                    self.prefill_here(i);
                }
            }
            WM_LBUTTONDOWN | WM_MOUSEMOVE
                if !self.drag
                    && self.tabs[self.active].browser.is_some()
                    && x < self.rect().right * self.tabs[self.active].ratio / 1000 - 3 =>
            {
                if msg.message == WM_LBUTTONDOWN && y < 68 {
                    self.tabs[self.active].browser.as_ref().unwrap().click(x);
                }
            }
            WM_LBUTTONDOWN => {
                self.drag = true;
                unsafe {
                    SetCapture(self.h);
                }
            }
            WM_MOUSEMOVE if y >= 34 || self.drag => {
                unsafe {
                    SetCursor(LoadCursorW(null_mut(), IDC_SIZEWE));
                }
                if self.drag {
                    self.tabs[self.active].ratio =
                        (x * 1000 / self.rect().right.max(1)).clamp(150, 850);
                    self.layout();
                }
            }
            WM_LBUTTONUP if self.drag => {
                self.drag = false;
                unsafe {
                    ReleaseCapture();
                }
                self.draw();
            }
            _ => return false,
        }
        true
    }
}
fn alert(s: &str) {
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(s).as_ptr(),
            wide("AiCmd").as_ptr(),
            MB_ICONERROR,
        );
    }
}
fn run() -> anyhow::Result<()> {
    unsafe {
        SetProcessDPIAware();
        use windows::Win32::System::Com::*;
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let inst = GetModuleHandleW(null());
        let cls = wide("AiCmdMain");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(window),
            hInstance: inst,
            lpszClassName: cls.as_ptr(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            ..Default::default()
        });
        let h = CreateWindowExW(
            0,
            cls.as_ptr(),
            wide("AiCmd").as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1200,
            760,
            null_mut(),
            null_mut(),
            inst,
            null(),
        );
        anyhow::ensure!(!h.is_null(), "Window creation failed");
        ROOT.store(h as usize, Ordering::Relaxed);
        let mut app = App {
            h,
            inst,
            tabs: vec![],
            active: 0,
            drag: false,
            timer: None,
        };
        let kind = startup_kind(std::env::args().nth(1).as_deref());
        app.add(kind)?;
        ShowWindow(h, SW_SHOW);
        app.focus();
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if !app.handle(&msg) {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            app.tick();
        }
        drop(app);
        DestroyWindow(h);
        CoUninitialize();
    }
    Ok(())
}
fn main() {
    let mode = std::env::args().nth(1);
    if matches!(mode.as_deref(), Some("--mcp" | "--mcp-browser")) {
        let _ = mcp::run(mode.as_deref() == Some("--mcp-browser"));
    } else if let Err(e) = run() {
        alert(&e.to_string())
    }
}
#[test]
fn startup_defaults_to_powershell() {
    assert_eq!(NAMES[startup_kind(None)], "PowerShell");
    assert_eq!(NAMES[startup_kind(Some("unknown"))], "PowerShell");
    for (i, name) in NAMES.iter().enumerate() {
        assert_eq!(startup_kind(Some(&name.to_lowercase())), i);
    }
}
#[test]
fn nested_dispatch_releases_output_notification() {
    QUEUED.store(true, Ordering::Release);
    // A modal menu dispatches directly to the window procedure.
    unsafe { window(null_mut(), WM_APP, 0, 0) };
    assert!(!QUEUED.load(Ordering::Acquire));
}
#[test]
fn launcher_hit_regions() {
    assert_eq!((LAUNCH_LABELS[2], NAMES[2]), ("OPCode", "OpenCode"));
    for width in [100, 180, 600] {
        let bar = Launcher::new(300, 300 + width);
        for (i, r) in bar.buttons.iter().enumerate() {
            assert_eq!(bar.hit((r.left + r.right) / 2, r.top + 12), Some(i));
            assert!(r.bottom <= bar.bottom);
        }
        assert_eq!(bar.hit(299, 50), None);
    }
}
