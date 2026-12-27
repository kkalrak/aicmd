use crate::{Launcher, POWERSHELL, agent::Session, browser::Browser, mcp, panel::Panel};
use std::time::Instant;
use windows_sys::Win32::{
    Foundation::{HINSTANCE, HWND, RECT},
    UI::{
        Input::KeyboardAndMouse::{GetFocus, SetFocus},
        WindowsAndMessaging::{SW_HIDE, ShowWindow},
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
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

    fn default_ratio(self) -> i32 {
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
    bridge: mcp::Bridge,
    pub session: Session,
    pub ratio: i32,
    pub focus: Focus,
    pub selection: usize,
}

impl Tab {
    pub fn new(
        parent: HWND,
        inst: HINSTANCE,
        tabs: &[Self],
        kind: TabKind,
        selection: usize,
    ) -> anyhow::Result<Self> {
        let session = Session::new()?;
        let bridge = mcp::Bridge::new(&session.pipe, session.token.clone())?;
        let mut agent = Panel::new(parent, inst, session.launcher(kind)?)?;
        let (workspace, focus) = match kind {
            TabKind::Shell => {
                let shell = Panel::new(parent, inst, session.shell()?)?;
                (Workspace::Shell(Box::new(shell)), Focus::Agent)
            }
            TabKind::Browser => {
                let env = tabs.iter().find_map(|tab| tab.browser()?.environment());
                (
                    Workspace::Browser(Browser::new(parent, inst, env)?),
                    Focus::Workspace,
                )
            }
        };
        if selection != POWERSHELL {
            agent.prefill(selection);
        }
        Ok(Self {
            agent,
            workspace,
            bridge,
            session,
            ratio: kind.default_ratio(),
            focus,
            selection,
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
                for (req, reply) in self.bridge.requests.try_iter() {
                    s.request(req, reply, &self.session.dir);
                }
                s.poll(visible)
            }
            Workspace::Browser(b) => {
                redraw = b.poll(&mut self.focus);
                for (req, reply) in self.bridge.requests.try_iter() {
                    b.request(req, reply);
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
        (redraw, deadline)
    }
}
