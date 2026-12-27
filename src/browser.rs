use super::*;
use std::sync::mpsc::{self, Receiver, Sender};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::core::{Interface, PCWSTR, PWSTR};
use windows_sys::Win32::UI::Controls::{EM_SETCUEBANNER, EM_SETSEL};

pub const SHORTCUT: u32 = WM_APP + 20;
type Environment = ICoreWebView2Environment;
type Controller = ICoreWebView2Controller;
enum Event {
    Environment(Environment),
    Ready(Controller),
    Failed(String),
    Changed,
    Focus,
    Location,
    Icon(Vec<u8>),
}
pub struct Browser {
    edit: HWND,
    env: Option<Environment>,
    controller: Option<Controller>,
    view: Option<ICoreWebView2>,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    bounds: windows::Win32::Foundation::RECT,
    visible: bool,
    idle: Option<std::time::Instant>,
    title: String,
    url: String,
    pending: Option<String>,
    error: Option<String>,
    icon: HICON,
    back: bool,
    forward: bool,
}

// Leave at least 60 pixels for text before showing the navigation controls.
fn navigation_width(width: i32) -> i32 {
    if width >= 171 { 90 } else { 0 }
}

fn address(input: &str) -> String {
    let s = input.trim();
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        return s.to_owned();
    }
    let host = lower.split(['/', '?', '#']).next().unwrap_or_default();
    let local = host.split(':').next() == Some("localhost")
        || host.starts_with("127.")
        || host.starts_with("[::1]");
    if !s.contains(char::is_whitespace)
        && (local || host.contains('.'))
        && !host.contains('@')
        && !s.contains("://")
    {
        return format!("{}://{s}", if local { "http" } else { "https" });
    }
    search_url(s)
}
pub fn search_url(s: &str) -> String {
    let mut url = "https://www.google.com/search?q=".to_string();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() {
            url.push(b as char)
        } else {
            url.push_str(&format!("%{b:02X}"))
        }
    }
    url
}

impl Browser {
    pub fn new(parent: HWND, inst: HINSTANCE, env: Option<Environment>) -> anyhow::Result<Self> {
        let (tx, rx) = mpsc::channel();
        unsafe {
            if let Some(env) = env {
                tx.send(Event::Environment(env)).ok();
            } else {
                // Separate test and release hosts cannot reliably share a
                // running WebView2 profile. Keep test data out of the user profile.
                #[cfg(test)]
                let profile = std::env::current_exe()?.with_file_name("WebView2-test");
                #[cfg(not(test))]
                let profile = std::path::PathBuf::from(
                    std::env::var_os("LOCALAPPDATA")
                        .ok_or_else(|| anyhow::anyhow!("Missing LOCALAPPDATA"))?,
                )
                .join("AiCmd")
                .join("WebView2");
                let send = tx.clone();
                let cb = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
                    move |hr, env| {
                        let _ = send.send(match (hr, env) {
                            (Ok(()), Some(e)) => Event::Environment(e),
                            (hr, _) => Event::Failed(format!("WebView2 Runtime: {hr:?}")),
                        });
                        Ok(())
                    },
                ));
                CreateCoreWebView2EnvironmentWithOptions(
                    PCWSTR::null(),
                    PCWSTR(wide(&profile.to_string_lossy()).as_ptr()),
                    None,
                    &cb,
                )
                .map_err(|e| anyhow::anyhow!("WebView2 Runtime: {e}"))?;
            }
            let edit = CreateWindowExW(
                0,
                wide("EDIT").as_ptr(),
                null(),
                WS_CHILD | ES_AUTOHSCROLL as u32,
                0,
                0,
                1,
                1,
                parent,
                null_mut(),
                inst,
                null(),
            );
            anyhow::ensure!(!edit.is_null(), "Cannot create address bar");
            SendMessageW(
                edit,
                WM_SETFONT,
                GetStockObject(DEFAULT_GUI_FONT) as usize,
                0,
            );
            SendMessageW(
                edit,
                EM_SETCUEBANNER,
                1,
                wide("Search or enter address").as_ptr() as isize,
            );
            Ok(Self {
                edit,
                env: None,
                controller: None,
                view: None,
                tx,
                rx,
                bounds: Default::default(),
                visible: false,
                idle: None,
                title: String::new(),
                url: String::new(),
                pending: None,
                error: None,
                icon: null_mut(),
                back: false,
                forward: false,
            })
        }
    }
    pub fn environment(&self) -> Option<Environment> {
        self.env.clone()
    }
    fn create(&mut self, env: Environment) -> windows::core::Result<()> {
        let tx = self.tx.clone();
        let cb = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |hr, c| {
            let event = match (hr, c) {
                (Ok(()), Some(c)) => Event::Ready(c),
                (hr, _) => Event::Failed(format!("WebView2: {hr:?}")),
            };
            if let Err(mpsc::SendError(Event::Ready(c))) = tx.send(event) {
                unsafe {
                    let _ = c.Close();
                }
            }
            Ok(())
        }));
        unsafe {
            env.CreateCoreWebView2Controller(
                windows::Win32::Foundation::HWND(GetParent(self.edit)),
                &cb,
            )?;
        }
        self.env = Some(env);
        Ok(())
    }
    fn setup(&mut self, c: Controller) -> windows::core::Result<()> {
        unsafe {
            self.controller = Some(c.clone());
            c.SetBounds(self.bounds)?;
            c.SetIsVisible(self.visible)?;
            let v = c.CoreWebView2()?;
            let mut token = 0;
            let tx = self.tx.clone();
            c.add_GotFocus(
                &FocusChangedEventHandler::create(Box::new(move |_, _| {
                    let _ = tx.send(Event::Focus);
                    Ok(())
                })),
                &mut token,
            )?;
            let tx = self.tx.clone();
            let parent = GetParent(self.edit);
            c.add_AcceleratorKeyPressed(
                &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                    if let Some(a) = args {
                        let mut kind = COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN;
                        a.KeyEventKind(&mut kind)?;
                        if kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                            && GetKeyState(VK_CONTROL as i32) < 0
                        {
                            let mut key = 0;
                            a.VirtualKey(&mut key)?;
                            let shift = GetKeyState(VK_SHIFT as i32) < 0;
                            match key as u16 {
                                VK_L => {
                                    a.SetHandled(true)?;
                                    let _ = tx.send(Event::Location);
                                    crate::wake();
                                }
                                VK_TAB | VK_T | VK_W | VK_B if key as u16 == VK_TAB || shift => {
                                    a.SetHandled(true)?;
                                    PostMessageW(parent, SHORTCUT, key as usize, shift as isize);
                                }
                                _ => {}
                            }
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            let tx = self.tx.clone();
            v.add_DocumentTitleChanged(
                &DocumentTitleChangedEventHandler::create(Box::new(move |_, _| {
                    let _ = tx.send(Event::Changed);
                    Ok(())
                })),
                &mut token,
            )?;
            let tx = self.tx.clone();
            v.add_SourceChanged(
                &SourceChangedEventHandler::create(Box::new(move |_, _| {
                    let _ = tx.send(Event::Changed);
                    Ok(())
                })),
                &mut token,
            )?;
            let tx = self.tx.clone();
            v.add_HistoryChanged(
                &HistoryChangedEventHandler::create(Box::new(move |_, _| {
                    let _ = tx.send(Event::Changed);
                    Ok(())
                })),
                &mut token,
            )?;
            if let Ok(web) = v.cast::<ICoreWebView2_15>() {
                let tx = self.tx.clone();
                web.add_FaviconChanged(
                    &FaviconChangedEventHandler::create(Box::new(move |sender, _| {
                        if let Some(sender) = sender {
                            let tx = tx.clone();
                            sender.cast::<ICoreWebView2_15>()?.GetFavicon(
                                COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG,
                                &GetFaviconCompletedHandler::create(Box::new(move |_, stream| {
                                    let mut bytes = vec![0; 262144];
                                    let mut n = 0;
                                    if let Some(stream) = stream {
                                        let _ = stream.Read(
                                            bytes.as_mut_ptr().cast(),
                                            bytes.len() as u32,
                                            Some(&mut n),
                                        );
                                    }
                                    bytes.truncate(n as usize);
                                    let _ = tx.send(Event::Icon(bytes));
                                    Ok(())
                                })),
                            )?;
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;
            }
            if self.pending.is_none() {
                let start = wide(
                    r#"<!doctype html><meta charset=utf-8><title>Browser</title><style>body{background:#10151e;color:#e4eef6;font:15px Segoe UI;display:grid;place-content:center;height:100vh;margin:0;text-align:center}b{font-size:24px;margin-bottom:12px}span{color:#99abbb}kbd{color:#6ee7c1}</style><b>AiCmd</b><span><kbd>Ctrl + L</kbd> &nbsp; Search or enter address</span>"#,
                );
                v.NavigateToString(PCWSTR(start.as_ptr()))?;
            }
            self.view = Some(v);
            if let Some(url) = self.pending.take() {
                self.navigate(url);
            }
            Ok(())
        }
    }

    fn refresh(&mut self) {
        if let Some(v) = &self.view {
            unsafe {
                let mut text = PWSTR::null();
                if v.DocumentTitle(&mut text).is_ok() {
                    self.title = take_pwstr(text);
                }
                let mut text = PWSTR::null();
                if v.Source(&mut text).is_ok() {
                    let mut url = take_pwstr(text);
                    if url == "about:blank" {
                        url.clear();
                    }
                    if url != self.url {
                        self.url = url;
                        SetWindowTextW(self.edit, wide(&self.url).as_ptr());
                    }
                }
                let mut flag = Default::default();
                self.back = v.CanGoBack(&mut flag).is_ok() && flag.as_bool();
                self.forward = v.CanGoForward(&mut flag).is_ok() && flag.as_bool();
            }
        }
    }
    pub fn poll(&mut self, focus: &mut Focus) -> bool {
        let mut changed = false;
        if unsafe { GetFocus() } == self.edit {
            *focus = Focus::Workspace;
        }
        while let Ok(event) = self.rx.try_recv() {
            changed = true;
            let result = match event {
                Event::Environment(e) => self.create(e),
                Event::Ready(c) => self.setup(c),
                Event::Failed(e) => {
                    self.error = Some(e);
                    continue;
                }
                Event::Changed => {
                    self.refresh();
                    continue;
                }
                Event::Focus => {
                    *focus = Focus::Workspace;
                    continue;
                }
                Event::Location => {
                    if self.visible {
                        self.focus();
                    }
                    continue;
                }
                Event::Icon(mut data) => {
                    unsafe {
                        if !self.icon.is_null() {
                            DestroyIcon(self.icon);
                        }
                        self.icon = if data.is_empty() {
                            null_mut()
                        } else {
                            CreateIconFromResourceEx(
                                data.as_mut_ptr(),
                                data.len() as u32,
                                1,
                                0x30000,
                                16,
                                16,
                                0,
                            )
                        };
                    }
                    continue;
                }
            };
            if let Err(e) = result {
                self.error = Some(e.to_string());
            }
        }
        changed
    }
    pub fn layout(&mut self, width: i32, height: i32) {
        self.bounds = windows::Win32::Foundation::RECT {
            left: 0,
            top: 68,
            right: width.max(1),
            bottom: height.max(69),
        };
        if !self.visible
            && let Some(v) = &self.view
            && let Ok(v) = v.cast::<ICoreWebView2_3>()
        {
            unsafe {
                let _ = v.Resume();
            }
        }
        self.visible = true;
        unsafe {
            let left = navigation_width(width) + 9;
            MoveWindow(self.edit, left, 43, (width - left - 12).max(1), 18, 1);
            ShowWindow(self.edit, SW_SHOWNA);
            if let Some(c) = &self.controller {
                let _ = c.SetBounds(self.bounds);
                let _ = c.SetIsVisible(true);
            }
        }
    }
    pub fn hide(&mut self) {
        self.visible = false;
        self.idle.get_or_insert_with(std::time::Instant::now);
        unsafe {
            ShowWindow(self.edit, SW_HIDE);
            if let Some(c) = &self.controller {
                let _ = c.SetIsVisible(false);
            }
        }
        self.idle_deadline();
    }
    pub fn request(&mut self, req: serde_json::Value, reply: mcp::Reply) {
        let Some(v) = &self.view else {
            let _ = reply.send(mcp::error("WebView2 unavailable or still starting"));
            return;
        };
        if !self.visible
            && let Ok(v) = v.cast::<ICoreWebView2_3>()
        {
            unsafe {
                let _ = v.Resume();
            }
        }
        let duration = mcp::timeout(&req).unwrap_or_default();
        let wait = if req["name"] == "browser_wait" {
            duration
        } else {
            std::time::Duration::ZERO
        };
        self.idle = Some(std::time::Instant::now() + wait + std::time::Duration::from_secs(15));
        if let Err(e) = crate::browser_mcp::dispatch(v, req, reply.clone()) {
            let _ = reply.send(mcp::error(&e.to_string()));
        }
    }
    pub fn idle_deadline(&mut self) -> Option<std::time::Instant> {
        if self.visible {
            return None;
        }
        if let Some(at) = self.idle
            && at > std::time::Instant::now()
        {
            return Some(at);
        }
        if self.idle.take().is_some()
            && let Some(v) = &self.view
            && let Ok(v) = v.cast::<ICoreWebView2_3>()
        {
            unsafe {
                let _ = v.TrySuspend(&TrySuspendCompletedHandler::create(Box::new(|_, _| Ok(()))));
            }
        }
        None
    }
    pub fn focus(&self) {
        unsafe {
            SetFocus(self.edit);
            SendMessageW(self.edit, EM_SETSEL, 0, -1);
        }
    }
    fn navigate(&mut self, url: String) {
        if let Some(v) = &self.view {
            unsafe {
                if v.Navigate(PCWSTR(wide(&url).as_ptr())).is_err() {
                    self.focus();
                }
                if self.visible
                    && GetFocus() == self.edit
                    && let Some(c) = &self.controller
                {
                    let _ = c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
                }
            }
        } else {
            self.pending = Some(url);
        }
    }
    pub fn handle(&mut self, msg: &MSG) -> bool {
        if msg.hwnd != self.edit || msg.message != WM_KEYDOWN {
            return false;
        }
        unsafe {
            match msg.wParam as u16 {
                VK_L | VK_A if GetKeyState(VK_CONTROL as i32) < 0 => self.focus(),
                VK_RETURN => {
                    let mut buf = vec![0; GetWindowTextLengthW(self.edit) as usize + 1];
                    let n = GetWindowTextW(self.edit, buf.as_mut_ptr(), buf.len() as i32);
                    let text = String::from_utf16_lossy(&buf[..n as usize]);
                    if !text.trim().is_empty() {
                        self.navigate(address(&text));
                    }
                }
                VK_ESCAPE => {
                    SetWindowTextW(self.edit, wide(&self.url).as_ptr());
                    self.focus();
                }
                VK_F5 => self.navigate_history(2),
                _ => return false,
            }
        }
        true
    }
    pub fn click(&self, x: i32) {
        if x >= navigation_width(self.bounds.right) {
            self.focus();
            return;
        }
        self.navigate_history(x / 30);
    }
    fn navigate_history(&self, button: i32) {
        if let Some(v) = &self.view {
            unsafe {
                let _ = match button {
                    0 if self.back => v.GoBack(),
                    1 if self.forward => v.GoForward(),
                    2 => v.Reload(),
                    _ => return,
                };
            }
        }
    }
    pub fn tab_title(&self, dc: HDC, x: i32) -> String {
        if self.icon.is_null() {
            label(
                dc,
                "◎",
                RECT {
                    left: x + 9,
                    right: x + 29,
                    top: 0,
                    bottom: 34,
                },
                0xc1e76e,
            );
        } else {
            unsafe {
                DrawIconEx(dc, x + 8, 9, self.icon, 16, 16, 0, null_mut(), DI_NORMAL);
            }
        }
        if self.title.is_empty() || self.title == "about:blank" {
            "Browser".into()
        } else {
            self.title.clone()
        }
    }
    pub fn draw(&self, dc: HDC, width: i32) {
        let bar = RECT {
            left: 0,
            top: 34,
            right: width,
            bottom: 68,
        };
        fill(dc, bar, 0x1e1510);
        let nav = navigation_width(width);
        if nav != 0 {
            for (i, (name, enabled)) in [("←", self.back), ("→", self.forward), ("↻", true)]
                .into_iter()
                .enumerate()
            {
                let x = i as i32 * 30;
                label(
                    dc,
                    name,
                    RECT {
                        left: x + 8,
                        right: (x + 30).min(width),
                        ..bar
                    },
                    if enabled { 0xf6eee4 } else { 0x8d8073 },
                );
            }
        }
        fill(
            dc,
            RECT {
                left: nav + 1,
                right: width - 5,
                top: 38,
                bottom: 64,
            },
            0x362b21,
        );
        if self.view.is_none() {
            let r = RECT {
                left: 0,
                right: width,
                top: 68,
                bottom: self.bounds.bottom,
            };
            fill(dc, r, 0x17110e);
            label(
                dc,
                self.error.as_deref().unwrap_or("Starting WebView2…"),
                RECT { left: 20, ..r },
                0xf6eee4,
            );
        }
    }
}
impl Drop for Browser {
    fn drop(&mut self) {
        unsafe {
            if let Some(c) = self.controller.take() {
                let _ = c.Close();
            }
            if !self.icon.is_null() {
                DestroyIcon(self.icon);
            }
            DestroyWindow(self.edit);
        }
    }
}
#[test]
fn browser_addresses() {
    assert_eq!(address(" localhost:3000 "), "http://localhost:3000");
    assert_eq!(address("example.com"), "https://example.com");
    assert_eq!(address("https://example.com/a"), "https://example.com/a");
    assert_eq!(
        address("a & b"),
        "https://www.google.com/search?q=a%20%26%20b"
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use windows::Win32::System::Com::*;

    fn pump(app: &mut App, check: impl Fn(&Browser) -> bool) {
        let start = Instant::now();
        loop {
            let mut msg = MSG::default();
            unsafe {
                if PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    if !app.handle(&msg) {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                } else {
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
            app.tick();
            let b = app.tabs[app.active].browser().unwrap();
            assert!(b.error.is_none(), "{:?}", b.error);
            if check(b) {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(15),
                "WebView timed out: {} {}",
                b.url,
                b.title
            );
        }
    }

    #[test]
    #[ignore = "Requires the WebView2 Runtime and a Windows desktop"]
    fn webview_tabs() {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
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
            let mut app = App {
                h,
                inst,
                tabs: vec![],
                active: 0,
                drag: false,
                timer: None,
            };
            app.open(TabKind::Shell, POWERSHELL).unwrap();
            assert_eq!(app.tabs[0].ratio, 500);
            assert!(app.shortcut(VK_B, true));
            assert_eq!(app.tabs[1].ratio, 700);
            assert!(app.tabs[1].browser().is_some());

            pump(&mut app, |b| b.title == "Browser");
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap().to_string();
            let server = std::thread::spawn(move || {
                use std::io::{Read, Write};
                loop {
                    let (mut sock, _) = listener.accept().unwrap();
                    sock.set_read_timeout(Some(Duration::from_millis(500)))
                        .unwrap();
                    let mut bytes = [0; 4096];
                    if !matches!(sock.read(&mut bytes),Ok(n) if n>0) {
                        continue;
                    }
                    sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n<title>AiCmd test</title>").unwrap();
                    break;
                }
            });
            let edit = app.tabs[1].browser().unwrap().edit;
            SetWindowTextW(edit, wide(&addr).as_ptr());
            assert!(app.handle(&MSG {
                hwnd: edit,
                message: WM_KEYDOWN,
                wParam: VK_RETURN as usize,
                ..Default::default()
            }));
            pump(&mut app, |b| b.title == "AiCmd test");
            server.join().unwrap();
            // A narrow split must keep the edit control entirely on the left.
            for width in [500, 1200, 1600] {
                MoveWindow(h, 0, 0, width, 760, 1);
                app.tabs[1].ratio = 150;
                app.layout();
                let mut address = RECT::default();
                let mut right = RECT::default();
                assert_ne!(GetWindowRect(edit, &mut address), 0);
                assert_ne!(GetWindowRect(app.tabs[1].agent.hwnd, &mut right), 0);
                assert!(address.right < right.left && address.right - address.left >= 40);
            }
            for _ in 0..10 {
                assert!(app.shortcut(VK_TAB, false));
                assert_eq!(app.active, 0);
                assert_eq!(app.tabs[0].ratio, 500);
                assert!(app.shortcut(VK_TAB, true));
                assert_eq!(app.active, 1);
                assert_eq!(app.tabs[1].ratio, 150);
            }
            app.select(0);
            assert!(!app.tabs[1].browser().unwrap().visible);
            assert!(app.shortcut(VK_B, true));
            assert_eq!(app.tabs[2].ratio, 700);
            pump(&mut app, |b| b.title == "Browser");
            assert!(app.shortcut(VK_W, true));
            assert_eq!(app.tabs[1].browser().unwrap().title, "AiCmd test");
            app.close(1);
            assert_eq!(app.active, 0);
            drop(app);
            DestroyWindow(h);
            CoUninitialize();
        }
    }
}
