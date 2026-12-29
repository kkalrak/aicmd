use crate::{job, wake};
use alacritty_terminal::grid::Dimensions;
use anyhow::{Result, ensure};
use portable_pty::{CommandBuilder, PtySize, native_pty_system};

use std::{
    io::{Read, Write},
    os::windows::io::{AsRawHandle, OwnedHandle},
    sync::mpsc::{self, Receiver, SyncSender},
    thread,
};
use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Size(pub u16, pub u16);
impl Dimensions for Size {
    fn columns(&self) -> usize {
        self.0 as usize
    }
    fn screen_lines(&self) -> usize {
        self.1 as usize
    }
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }
}
impl Size {
    fn pty(self) -> PtySize {
        PtySize {
            cols: self.0,
            rows: self.1,
            ..Default::default()
        }
    }
}
pub struct Shell {
    _job: OwnedHandle,
    pub out: Receiver<Vec<u8>>,
    pub input: SyncSender<Vec<u8>>,
    resize: SyncSender<Size>,
}
impl Shell {
    pub fn start(mut cmd: CommandBuilder, size: Size) -> Result<Self> {
        if cmd.get_argv().first().is_some_and(|name| name == "pwsh") {
            cmd.get_argv_mut()[0] = crate::agent::find("pwsh")
                .unwrap_or_else(|| "powershell.exe".into())
                .into();
        }
        let job = job::create()?;

        let pair = native_pty_system().openpty(size.pty())?;
        let mut reader = pair.master.try_clone_reader()?;
        let mut writer = pair.master.take_writer()?;
        let mut child = pair.slave.spawn_command(cmd)?;
        let assigned = child
            .as_raw_handle()
            .is_some_and(|h| unsafe { AssignProcessToJobObject(job.as_raw_handle(), h) != 0 });
        if !assigned {
            let _ = child.kill();
        }
        ensure!(assigned, "PowerShell job assignment failed");
        drop(pair.slave);
        let (output, out) = mpsc::sync_channel(48);
        let (input, rx) = mpsc::sync_channel::<Vec<u8>>(256);
        let (resize, sizes) = mpsc::sync_channel::<Size>(64);
        thread::spawn(move || {
            let mut bytes = [0; 8192];
            while let Ok(n) = reader.read(&mut bytes) {
                if n == 0 || output.send(bytes[..n].to_vec()).is_err() {
                    break;
                }
                wake();
            }
            drop(output);
            wake();
        });
        thread::spawn(move || {
            for bytes in rx {
                if writer.write_all(&bytes).is_err() {
                    break;
                }
            }
        });
        thread::spawn(move || {
            while let Ok(first) = sizes.recv() {
                let size = sizes.try_iter().last().unwrap_or(first);
                let _ = pair.master.resize(size.pty());
            }
        });
        thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(Self {
            _job: job,
            out,
            input,
            resize,
        })
    }
    pub fn resize(&self, size: Size) {
        let _ = self.resize.try_send(size);
    }
}
