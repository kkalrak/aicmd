#![windows_subsystem = "windows"]
mod agent;
mod browser;
mod browser_mcp;
mod job;
mod mcp;
mod panel;
mod render;
mod restore;
mod shell;
mod tab;
use agent::NAMES;
use std::{
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};
use tab::{Focus, Tab, TabKind, Workspace};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Controls::{
            BP_PAINTPARAMS, BPBF_TOPDOWNDIB, BeginBufferedPaint, BufferedPaintInit,
            BufferedPaintUnInit, EndBufferedPaint,
        },
        Input::KeyboardAndMouse::*,
        WindowsAndMessaging::*,
    },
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
const LAUNCH_LABELS: [&str; 4] = ["Codex", "Claude", "OPCode", "Pi"];
const POWERSHELL: usize = LAUNCH_LABELS.len();

fn startup_kind(arg: Option<&str>) -> usize {
    arg.and_then(|s| NAMES.iter().position(|name| name.eq_ignore_ascii_case(s)))
        .unwrap_or(POWERSHELL)
}
static AVAILABLE: std::sync::OnceLock<[bool; 4]> = std::sync::OnceLock::new();
fn installed(i: usize) -> bool {
    AVAILABLE.get().is_some_and(|found| found[i])
}
fn scan_agents() {
    let _ = std::thread::Builder::new().spawn(|| {
        AVAILABLE.get_or_init(|| std::array::from_fn(|n| agent::find(NAMES[n]).is_some()));
        let h = ROOT.load(Ordering::Relaxed) as HWND;
        if !h.is_null() {
            unsafe {
                PostMessageW(h, WM_APP + 2, 0, 0);
            }
        }
    });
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
    buffered: bool,
}
impl Drop for App {
    fn drop(&mut self) {
        if self.buffered {
            unsafe { BufferedPaintUnInit() };
        }
    }
}
fn set_cursor(cursor: windows_sys::core::PCWSTR) {
    unsafe {
        SetCursor(LoadCursorW(null_mut(), cursor));
    }
}
fn child_window(parent: HWND, inst: HINSTANCE, class: &[u16], style: u32) -> HWND {
    unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            WS_CHILD | style,
            0,
            0,
            1,
            1,
            parent,
            null_mut(),
            inst,
            null(),
        )
    }
}
fn area(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}
fn fill(dc: HDC, r: RECT, rgb: u32) {
    unsafe {
        SetDCBrushColor(dc, rgb);
        FillRect(dc, &r, GetStockObject(DC_BRUSH) as _);
    }
}
fn label(dc: HDC, text: &str, rect: RECT, color: u32) {
    draw_text(dc, text, rect, color, DT_NOPREFIX);
}
fn draw_text(dc: HDC, text: &str, mut rect: RECT, color: u32, flags: u32) {
    unsafe {
        SetTextColor(dc, color);
        DrawTextW(
            dc,
            wide(text).as_mut_ptr(),
            -1,
            &mut rect,
            DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | flags,
        );
    }
}
impl App {
    fn new(h: HWND, inst: HINSTANCE) -> Self {
        Self {
            h,
            inst,
            tabs: vec![],
            active: 0,
            drag: false,
            timer: None,
            buffered: unsafe { BufferedPaintInit() >= 0 },
        }
    }
    fn rect(&self) -> RECT {
        let mut r = RECT::default();
        unsafe {
            GetClientRect(self.h, &mut r);
        }
        r
    }
    fn status(&self, text: &str) {
        unsafe {
            let dc = GetDC(self.h);
            let rect = self.rect();
            fill(dc, rect, 0x17110e);
            SetBkMode(dc, TRANSPARENT as _);
            draw_text(dc, text, rect, 0xf6eee4, DT_CENTER | DT_NOPREFIX);
            ReleaseDC(self.h, dc);
        }
    }

    fn notice(&self, text: &str) {
        unsafe {
            SetWindowTextW(self.h, wide(&format!("AiCmd — {text}")).as_ptr());
        }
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
        let tab = &self.tabs[self.active];
        let split = tab.split(r.right);
        let bar = Launcher::new(split + 3, r.right);
        unsafe {
            let screen = GetDC(self.h);
            // Batch the tab strip and agent buttons into one screen update.
            // Exclude the workspace below the strip, including its address bar.
            let mut dc = null_mut();
            let buffer = if self.buffered {
                let exclude = area(0, 34, split + 3, bar.bottom);
                let params = BP_PAINTPARAMS {
                    cbSize: size_of::<BP_PAINTPARAMS>() as u32,
                    prcExclude: &exclude,
                    ..Default::default()
                };
                BeginBufferedPaint(
                    screen,
                    &RECT {
                        bottom: bar.bottom,
                        ..r
                    },
                    BPBF_TOPDOWNDIB,
                    &params,
                    &mut dc,
                )
            } else {
                0
            };
            if buffer == 0 {
                dc = screen;
            }
            SetBkMode(dc, TRANSPARENT as _);
            let old = SelectObject(dc, GetStockObject(DEFAULT_GUI_FONT));
            fill(dc, RECT { bottom: 34, ..r }, 0x17110e);
            fill(dc, area(split + 3, 34, r.right, bar.bottom), 0x1e1510);
            for (i, button) in bar.buttons.into_iter().enumerate() {
                let active = tab.selection == i;
                fill(dc, button, if active { 0x433c1c } else { 0x362b21 });
                let color = if tab.connection.is_none() || !installed(i) {
                    0x8d8073
                } else if active {
                    0xc1e76e
                } else {
                    0xf6eee4
                };
                draw_text(dc, LAUNCH_LABELS[i], button, color, DT_CENTER);
            }
            let mut x = 0;
            for (i, t) in self.tabs.iter().enumerate().skip(first) {
                if x + w > r.right - 36 {
                    break;
                }
                let rect = area(x + 1, 0, x + w - 1, 34);
                let selected = i == self.active;
                fill(dc, rect, if selected { 0x2f241a } else { 0x211912 });
                if selected {
                    fill(dc, RECT { bottom: 2, ..rect }, 0xc1e76e);
                }
                let (title, offset) = if let Some(b) = t.browser() {
                    (b.tab_title(dc, x), 30)
                } else {
                    (format!(">_  {} · {}", NAMES[t.selection], t.folder()), 11)
                };
                let color = if selected { 0xf6eee4 } else { 0xbbab99 };
                label(dc, &title, area(x + offset, 0, x + w - 23, 34), color);
                label(dc, "×", area(x + w - 19, 0, rect.right, 34), 0xbba795);
                x += w;
            }
            label(dc, "＋", area(x + 10, 0, x + 38, 34), 0xc1e76e);
            SelectObject(dc, old);
            if buffer != 0 {
                EndBufferedPaint(buffer, 1);
            }
            fill(
                screen,
                area(split - 3, 34, split + 3, r.bottom),
                if self.drag { 0xc1e76e } else { 0x362b21 },
            );
            if let Some(b) = tab.browser() {
                SetBkMode(screen, TRANSPARENT as _);
                let old = SelectObject(screen, GetStockObject(DEFAULT_GUI_FONT));
                b.draw(screen, split - 3);
                SelectObject(screen, old);
            }
            ReleaseDC(self.h, screen);
        }
    }
    fn layout(&mut self) {
        let r = self.rect();
        if r.right < 10 || r.bottom < 36 {
            return;
        }
        self.tabs[self.active].layout(r);
        self.draw();
    }
    fn focus(&self) {
        self.tabs[self.active].restore_focus();
    }
    fn select(&mut self, i: usize) {
        // Menu dispatch may commit IME text while the outer message loop is paused.
        // Deliver it before transfer_views reuses the terminal window handles.
        self.drain_sent_chars();
        if let Ok([old, new]) = self.tabs.get_disjoint_mut([self.active, i]) {
            old.transfer_views(new);
        }
        self.active = i;
        self.layout();
        self.focus();
    }
    fn open(&mut self, kind: TabKind, selection: usize) -> anyhow::Result<()> {
        self.open_saved(restore::SavedTab::new(kind)?, selection)
    }
    fn open_saved(&mut self, saved: restore::SavedTab, selection: usize) -> anyhow::Result<()> {
        let tab = Tab::new(self.h, self.inst, &self.tabs, saved, selection)?;
        self.tabs.push(tab);
        self.select(self.tabs.len() - 1);
        Ok(())
    }
    fn prefill_here(&mut self, kind: usize) {
        let tab = &mut self.tabs[self.active];
        tab.agent.prefill(kind);
        tab.focus = Focus::Agent;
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
    fn new_tab(&mut self, kind: TabKind) {
        if let Err(e) = self.open(kind, POWERSHELL) {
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
            match id {
                1 => self.new_tab(TabKind::Shell),
                2 => self.new_tab(TabKind::Browser),
                _ => {}
            }
        }
    }
    fn tick(&mut self) {
        let mut pending: Option<std::time::Instant> = None;
        let mut redraw = false;
        for (i, t) in self.tabs.iter_mut().enumerate() {
            let (changed, deadline) = t.poll(i == self.active);
            redraw |= changed;
            if let Some(at) = deadline {
                pending = Some(pending.map_or(at, |prev| prev.min(at)));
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
            VK_T if shift => self.new_tab(TabKind::Shell),
            VK_B if shift => self.new_tab(TabKind::Browser),
            VK_W if shift => self.close(self.active),
            _ => return false,
        }
        true
    }
    fn drain_sent_chars(&mut self) {
        for ch in panel::take_sent_chars() {
            self.tabs[self.active].terminals().any(|p| p.key(&ch));
        }
    }
    fn handle(&mut self, msg: &MSG) -> bool {
        self.drain_sent_chars();
        let x = msg.lParam as i16 as i32;
        let y = (msg.lParam >> 16) as i16 as i32;
        if msg.message == WM_MOUSEWHEEL {
            let delta = (msg.wParam >> 16) as i16 as i32;
            return self.tabs[self.active]
                .terminals()
                .any(|pane| pane.wheel_at(POINT { x, y }, delta));
        }
        if msg.message == browser::SHORTCUT && msg.hwnd == self.h {
            self.shortcut(msg.wParam as u16, msg.lParam != 0);
            return true;
        }
        if let Workspace::Browser(b) = &mut self.tabs[self.active].workspace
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
            return self.tabs[self.active].terminals().any(|p| p.input(msg));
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
            WM_LBUTTONDOWN | WM_MOUSEMOVE => {
                let right = self.rect().right;
                let tab = &self.tabs[self.active];
                let split = tab.split(right);
                let click = msg.message == WM_LBUTTONDOWN;
                if !self.drag && y >= 34 && x >= split + 3 {
                    let hit = Launcher::new(split + 3, right)
                        .hit(x, y)
                        .filter(|&i| tab.connection.is_some() && installed(i));
                    if !click {
                        set_cursor(if hit.is_some() { IDC_HAND } else { IDC_ARROW });
                    } else if let Some(i) = hit {
                        self.prefill_here(i);
                    }
                } else if !self.drag
                    && x < split - 3
                    && let Some(b) = tab.browser()
                {
                    if click && y < 68 {
                        b.click(x);
                    }
                } else if click {
                    self.drag = true;
                    unsafe {
                        SetCapture(self.h);
                    }
                } else if y >= 34 || self.drag {
                    set_cursor(IDC_SIZEWE);
                    if self.drag {
                        self.tabs[self.active].ratio = (x * 1000 / right.max(1)).clamp(150, 850);
                        self.layout();
                    }
                } else {
                    return false;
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
// Validate saved paths outside the UI thread. Esc abandons the read without
// letting this window overwrite the user's last session.
fn restore_startup(app: &mut App, store: &mut Option<restore::Store>) -> anyhow::Result<bool> {
    let Some(source) = store.take() else {
        return Ok(true);
    };
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new().spawn(move || {
        let result = source.load();
        let _ = tx.send((source, result));
        wake();
    })?;
    let mut msg = MSG::default();
    loop {
        match rx.try_recv() {
            Ok((source, result)) => {
                if let Some(saved) = result? {
                    saved.apply(app)?;
                }
                *store = Some(source);
                return Ok(true);
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                anyhow::bail!("Session reader stopped")
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
        unsafe {
            if GetMessageW(&mut msg, null_mut(), 0, 0) <= 0 {
                return Ok(false);
            }
            if msg.message == WM_KEYDOWN && msg.wParam == VK_ESCAPE as usize {
                app.notice("Session skipped · autosave off");
                return Ok(true);
            }
            if msg.message == WM_APP + 2 {
                app.status("Restoring session...  Esc: skip");
            } else {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

fn run() -> anyhow::Result<()> {
    unsafe {
        SetProcessDPIAware();
        use windows::Win32::System::Com::*;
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
        let mut app = App::new(h, inst);
        ShowWindow(h, SW_SHOW);
        UpdateWindow(h);
        app.status("Starting AiCmd...");
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok();
        if let Err(e) = &com {
            app.notice(&format!("COM initialization failed: {e}"));
        }
        scan_agents();
        let arg = std::env::args().nth(1);
        let mut store = if arg.is_none() {
            restore::Store::local()
        } else {
            None
        };
        match restore_startup(&mut app, &mut store) {
            Ok(false) => {
                DestroyWindow(h);
                if com.is_ok() {
                    CoUninitialize();
                }
                return Ok(());
            }
            Err(e) => app.notice(&format!("Session restore failed · autosave off: {e}")),
            Ok(true) => {}
        }
        if app.tabs.is_empty() {
            app.status("Starting PowerShell...");
            if let Err(e) = app.open(TabKind::Shell, startup_kind(arg.as_deref())) {
                store = None;
                app.notice(&format!("Basic PowerShell · MCP and autosave off: {e}"));
                app.tabs.push(Tab::basic(h, inst)?);
                app.select(0);
            }
        }
        const SAVE_TIMER: usize = 2;
        if store.is_some() {
            SetTimer(h, SAVE_TIMER, 2000, None);
        }
        app.focus();
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.hwnd == h && msg.message == WM_TIMER && msg.wParam == SAVE_TIMER {
                if let Some(store) = &mut store {
                    let _ = store.save(&app, false);
                }
            } else if !app.handle(&msg) {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            app.tick();
        }
        if let Some(store) = &mut store {
            KillTimer(h, SAVE_TIMER);
            if let Err(e) = store.save(&app, true) {
                alert(&format!("세션 저장 실패: {e}"));
            }
        }
        drop(app);
        DestroyWindow(h);
        if com.is_ok() {
            CoUninitialize();
        }
    }
    Ok(())
}
fn main() {
    let mode = std::env::args().nth(1);
    if let Some(kind) = [TabKind::Shell, TabKind::Browser]
        .into_iter()
        .find(|kind| mode.as_deref() == Some(kind.mcp_flag()))
    {
        let _ = mcp::run(kind);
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

#[cfg(test)]
impl App {
    fn for_test() -> Self {
        unsafe {
            let inst = GetModuleHandleW(null());
            let h = CreateWindowExW(
                0,
                wide("STATIC").as_ptr(),
                null(),
                WS_POPUP | WS_CLIPCHILDREN,
                0,
                0,
                1200,
                760,
                null_mut(),
                null_mut(),
                inst,
                null(),
            );
            assert!(!h.is_null());
            Self::new(h, inst)
        }
    }
}
