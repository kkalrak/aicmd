use crate::{Launcher, POWERSHELL, agent::Session, browser::Browser, mcp, panel::Panel};
use std::{borrow::Cow, time::Instant};
use windows_sys::Win32::{
    Foundation::{HINSTANCE, HWND, RECT},
    UI::{
        Input::KeyboardAndMouse::{GetFocus, SetFocus},
        WindowsAndMessaging::{SW_HIDE, ShowWindow},
    },
};

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum TabKind {
    Shell,
    Browser,
}

impl TabKind {
    pub fn mcp_flag(self) -> &'static str {
        match self {
            Self::Shell => "--mcp",
            Self::Browser => "--mcp-browser",
        }
    }
    pub fn guide(self) -> &'static str {
        match self {
            Self::Shell => crate::agent::GUIDE,
            Self::Browser => crate::agent::BROWSER_GUIDE,
        }
    }

    pub fn default_ratio(self) -> i32 {
        match self {
            Self::Shell => 500,
            Self::Browser => 700,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Agent,
    Workspace,
}

pub enum Workspace {
    Shell(Box<Panel>),
    Browser(Browser),
}

pub struct Tab {
    pub agent: Panel,
    pub workspace: Workspace,
    pub connection: Option<(mcp::Bridge, Session)>,
    pub ratio: i32,
    pub focus: Focus,
    pub selection: usize,
}

impl Tab {
    pub fn folder(&self) -> Cow<'_, str> {
        let path = &self.agent.directory;
        path.file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
    }

    pub fn new(
        parent: HWND,
        inst: HINSTANCE,
        tabs: &[Self],
        saved: crate::restore::SavedTab,
        selection: usize,
    ) -> anyhow::Result<Self> {
        let session = Session::new()?;
        let bridge = mcp::Bridge::new(&session.pipe, session.token.clone())?;
        let kind = saved.kind;
        let mut launcher = session.launcher(kind)?;
        launcher.cwd(&saved.agent_dir);
        let mut agent = Panel::new(parent, inst, launcher)?;
        let (workspace, focus) = match kind {
            TabKind::Shell => {
                let mut cmd = session.shell()?;
                if let Some(dir) = saved.shell_dir {
                    cmd.cwd(dir);
                }
                let shell = Panel::new(parent, inst, cmd)?;
                (Workspace::Shell(Box::new(shell)), Focus::Agent)
            }
            TabKind::Browser => {
                let env = tabs.iter().find_map(|tab| tab.browser()?.environment());
                let mut browser = Browser::new(parent, inst, env)?;
                if let Some(url) = saved.url {
                    browser.restore(url);
                }
                (Workspace::Browser(browser), Focus::Workspace)
            }
        };
        if selection != POWERSHELL {
            agent.prefill(selection);
        }
        Ok(Self {
            agent,
            workspace,
            connection: Some((bridge, session)),
            ratio: saved.ratio,
            focus,
            selection,
        })
    }

    // Keep both PowerShell panes usable even if the MCP pipe or temp files fail.
    pub fn basic(parent: HWND, inst: HINSTANCE) -> anyhow::Result<Self> {
        let panel = || Panel::new(parent, inst, Session::basic_shell()?);
        Ok(Self {
            agent: panel()?,
            workspace: Workspace::Shell(Box::new(panel()?)),
            connection: None,
            ratio: TabKind::Shell.default_ratio(),
            focus: Focus::Agent,
            selection: POWERSHELL,
        })
    }

    pub fn browser(&self) -> Option<&Browser> {
        match &self.workspace {
            Workspace::Browser(b) => Some(b),
            Workspace::Shell(_) => None,
        }
    }

    pub fn terminals(&mut self) -> impl Iterator<Item = &mut Panel> {
        let shell = match &mut self.workspace {
            Workspace::Shell(shell) => Some(shell.as_mut()),
            Workspace::Browser(_) => None,
        };
        std::iter::once(&mut self.agent).chain(shell)
    }

    pub fn split(&self, width: i32) -> i32 {
        width * self.ratio / 1000
    }

    pub fn layout(&mut self, rect: RECT) {
        let split = self.split(rect.right);
        let top = Launcher::new(split + 3, rect.right).bottom;
        match &mut self.workspace {
            Workspace::Browser(b) => b.layout(split - 3, rect.bottom),
            Workspace::Shell(s) => s.layout(0, 34, split - 3, rect.bottom - 34),
        }
        self.agent
            .layout(split + 3, top, rect.right - split - 3, rect.bottom - top);
    }

    pub fn restore_focus(&self) {
        let hwnd = match (&self.workspace, self.focus) {
            (_, Focus::Agent) => self.agent.hwnd,
            (Workspace::Shell(s), _) => s.hwnd,
            (Workspace::Browser(b), _) => return b.focus(),
        };
        unsafe {
            SetFocus(hwnd);
        }
    }

    pub fn transfer_views(&mut self, next: &mut Self) {
        match (&mut self.workspace, &mut next.workspace) {
            (Workspace::Browser(b), _) => b.hide(),
            (Workspace::Shell(s), Workspace::Shell(other)) => s.transfer_view(other),
            (Workspace::Shell(s), Workspace::Browser(_)) => unsafe {
                ShowWindow(s.hwnd, SW_HIDE);
            },
        }
        self.agent.transfer_view(&mut next.agent);
    }

    pub fn poll(&mut self, visible: bool) -> (bool, Option<Instant>) {
        let focus = unsafe { GetFocus() };
        if focus == self.agent.hwnd {
            self.focus = Focus::Agent;
        }
        let mut redraw = false;
        let left_deadline = match &mut self.workspace {
            Workspace::Shell(s) => {
                if focus == s.hwnd {
                    self.focus = Focus::Workspace;
                }
                if let Some((bridge, session)) = &self.connection {
                    for (req, reply) in bridge.requests.try_iter() {
                        s.request(req, reply, &session.dir);
                    }
                }
                let deadline = s.poll(visible);
                s.update_directory();
                deadline
            }
            Workspace::Browser(b) => {
                redraw = b.poll(&mut self.focus);
                if let Some((bridge, _)) = &self.connection {
                    for (req, reply) in bridge.requests.try_iter() {
                        b.request(req, reply);
                    }
                }
                b.idle_deadline()
            }
        };
        let deadline = [left_deadline, self.agent.poll(visible)]
            .into_iter()
            .flatten()
            .min();
        if let Some(selection) = self.agent.take_selection() {
            self.selection = selection;
            redraw = true;
        }
        if self.agent.update_directory() && matches!(self.workspace, Workspace::Shell(_)) {
            redraw = true;
        }
        (redraw, deadline)
    }
}
