use crate::{App, POWERSHELL, TabKind, Workspace};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub struct SavedTab {
    pub kind: TabKind,
    pub ratio: i32,
    pub agent_dir: PathBuf,
    pub shell_dir: Option<PathBuf>,
    pub url: Option<String>,
}

impl SavedTab {
    pub fn new(kind: TabKind) -> io::Result<Self> {
        let dir = std::env::current_dir()?;
        Ok(Self {
            kind,
            ratio: kind.default_ratio(),
            shell_dir: (kind == TabKind::Shell).then(|| dir.clone()),
            agent_dir: dir,
            url: None,
        })
    }
    fn validate(&mut self, fallback: &Path) {
        let check = |dir: &mut PathBuf| {
            if !dir.is_absolute() || !dir.is_dir() {
                *dir = fallback.into();
            }
        };
        check(&mut self.agent_dir);
        if let Some(dir) = &mut self.shell_dir {
            check(dir);
        }
        self.ratio = self.ratio.clamp(150, 850);
        self.url = self.url.take().filter(|s| web_address(s));
    }
}

// Persist only normal web navigations, never executable URLs or inline credentials.
fn web_address(s: &str) -> bool {
    let Some((scheme, tail)) = s.split_once("://") else {
        return false;
    };
    let host = tail.split(['/', '?', '#']).next().unwrap_or_default();
    (scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
        && !host.is_empty()
        && !host.contains('@')
        && !s.chars().any(char::is_control)
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct Snapshot {
    active: usize,
    tabs: Vec<SavedTab>,
}

impl Snapshot {
    fn capture(app: &App) -> Self {
        let tabs = app
            .tabs
            .iter()
            .map(|tab| {
                let (kind, shell_dir, url) = match &tab.workspace {
                    Workspace::Shell(shell) => {
                        (TabKind::Shell, Some(shell.directory.clone()), None)
                    }
                    Workspace::Browser(web) => (
                        TabKind::Browser,
                        None,
                        web.current_url()
                            .filter(|s| web_address(s))
                            .map(str::to_owned),
                    ),
                };
                SavedTab {
                    kind,
                    ratio: tab.ratio,
                    agent_dir: tab.agent.directory.clone(),
                    shell_dir,
                    url,
                }
            })
            .collect();
        Self {
            active: app.active,
            tabs,
        }
    }
}

pub struct Store {
    path: PathBuf,
    last: Option<Snapshot>,
}

impl Store {
    pub fn local() -> Option<Self> {
        let path = PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join("AiCmd")
            .join("session.json");
        Some(Self { path, last: None })
    }

    pub fn restore(&self, app: &mut App) -> bool {
        let Ok(bytes) = fs::read(&self.path) else {
            return false;
        };
        let Ok(saved) = serde_json::from_slice::<Snapshot>(&bytes) else {
            return false;
        };
        let Ok(fallback) = std::env::current_dir() else {
            return false;
        };
        let mut selected = 0;
        for (index, mut tab) in saved.tabs.into_iter().enumerate() {
            tab.validate(&fallback);
            if app.open_saved(tab, POWERSHELL).is_ok() && index <= saved.active {
                selected = app.active;
            }
        }
        if app.tabs.is_empty() {
            return false;
        }
        app.select(selected);
        true
    }

    pub fn save(&mut self, app: &App, closing: bool) -> io::Result<()> {
        let state = Snapshot::capture(app);
        if state.tabs.is_empty() || (!closing && self.last.as_ref() == Some(&state)) {
            return Ok(());
        }
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        // A concurrent window or interrupted write must not leave truncated JSON.
        let tmp = self
            .path
            .with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&tmp, serde_json::to_vec(&state)?)?;
        if let Err(e) = fs::rename(&tmp, &self.path) {
            let _ = fs::remove_file(tmp);
            return Err(e);
        }
        self.last = Some(state);
        Ok(())
    }

    #[cfg(test)]
    pub fn test_store(dir: &Path) -> Self {
        Self {
            path: dir.join("session.json"),
            last: None,
        }
    }
}

#[test]
fn validate_restore_data() {
    let dir = std::env::current_dir().unwrap();
    let mut tab = SavedTab::new(TabKind::Shell).unwrap();
    tab.agent_dir = PathBuf::from("missing");
    tab.ratio = 9999;
    tab.validate(&dir);
    assert_eq!(tab.agent_dir, dir);
    assert_eq!(tab.ratio, 850);
    for url in [
        "file:///local",
        "javascript:alert(1)",
        "https://user:pass@example.org",
        "about:blank",
        "data:text/plain,x",
    ] {
        assert!(!web_address(url));
    }
    assert!(web_address("http://localhost:8000/a?q=1#section"));
}
