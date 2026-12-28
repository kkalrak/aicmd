use super::*;
use alacritty_terminal::term::cell::Flags;
type Result<T> = std::result::Result<T, &'static str>;

fn count(args: &Value) -> Result<usize> {
    match args.get("count") {
        None => Ok(1),
        Some(n) => n
            .as_u64()
            .filter(|v| (1..=50).contains(v))
            .map(|n| n as usize)
            .ok_or("count must be 1..50"),
    }
}
fn key(key: &str, mode: TermMode) -> Result<String> {
    if key.is_empty() || key.len() > 32 || !key.is_ascii() || key.chars().any(char::is_control) {
        return Err("Invalid key");
    }
    let lower = key.to_ascii_lowercase();
    let mut parts = lower.split('+').collect::<Vec<_>>();
    let name = parts.pop().unwrap();
    let mut mods = 0;
    for part in parts {
        mods |= match part {
            "shift" => 1,
            "alt" => 2,
            "ctrl" => 4,
            _ => return Err("Unknown key modifier"),
        };
    }
    let cursor = match name {
        "up" => "A",
        "down" => "B",
        "right" => "C",
        "left" => "D",
        "home" => "H",
        "end" => "F",
        "f1" => "P",
        "f2" => "Q",
        "f3" => "R",
        "f4" => "S",
        _ => "",
    };
    if !cursor.is_empty() {
        return Ok(if mods != 0 {
            format!("\x1b[1;{}{cursor}", mods + 1)
        } else if name.starts_with('f') || mode.contains(TermMode::APP_CURSOR) {
            format!("\x1bO{cursor}")
        } else {
            format!("\x1b[{cursor}")
        });
    }
    let code = match name {
        "insert" => 2,
        "delete" | "del" => 3,
        "pageup" => 5,
        "pagedown" => 6,
        "f5" => 15,
        "f6" => 17,
        "f7" => 18,
        "f8" => 19,
        "f9" => 20,
        "f10" => 21,
        "f11" => 23,
        "f12" => 24,
        _ => 0,
    };
    if code > 0 {
        return Ok(if mods == 0 {
            format!("\x1b[{code}~")
        } else {
            format!("\x1b[{code};{}~", mods + 1)
        });
    }
    let mut text = match name {
        "enter" | "return" if mods == 0 => "\r".into(),
        "esc" | "escape" if mods == 0 => "\x1b".into(),
        "tab" if mods == 1 => "\x1b[Z".into(),
        "tab" if mods == 0 => "\t".into(),
        "backspace" if mods & 2 == 0 => backspace(mods & 4 != 0).into(),
        "space" if mods == 0 => " ".into(),
        _ if name.len() == 1 => {
            let c = name.as_bytes()[0];
            if mods & 4 != 0 {
                if !c.is_ascii_alphabetic() {
                    return Err("Expected Ctrl+letter");
                }
                char::from(c & 31).to_string()
            } else if mods & 1 != 0 || key.ends_with(char::is_uppercase) {
                name.to_uppercase()
            } else {
                name.into()
            }
        }
        _ => return Err("Unsupported key or chord"),
    };
    if mods & 2 != 0 {
        text.insert(0, '\x1b')
    }
    Ok(text)
}
pub(super) fn report(
    mode: TermMode,
    code: u8,
    x: usize,
    y: usize,
    release: bool,
) -> Result<Vec<u8>> {
    if mode.contains(TermMode::SGR_MOUSE) {
        let suffix = if release { 'm' } else { 'M' };
        return Ok(format!("\x1b[<{code};{x};{y}{suffix}").into_bytes());
    }
    let mut out = b"\x1b[M".to_vec();
    out.push(32 + if release { 3 } else { code });
    for pos in [x, y] {
        if mode.contains(TermMode::UTF8_MOUSE) {
            out.extend_from_slice(
                char::from_u32((pos + 32) as u32)
                    .ok_or("Invalid coordinate")?
                    .encode_utf8(&mut [0; 4])
                    .as_bytes(),
            )
        } else {
            out.push(
                (pos + 32)
                    .try_into()
                    .map_err(|_| "Legacy mouse coordinate exceeds 223")?,
            )
        }
    }
    Ok(out)
}

impl Console {
    pub(super) fn screen(&self) -> Value {
        let grid = self.term.grid();
        let offset = grid.display_offset();
        let mode = *self.term.mode();
        let mut lines = vec![String::new(); grid.screen_lines()];
        for entry in self.term.renderable_content().display_iter {
            if !entry.cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                let row = (entry.point.line.0 + offset as i32) as usize;
                let line = &mut lines[row];
                if entry.cell.flags.contains(Flags::HIDDEN) {
                    line.push(' ')
                } else {
                    line.push(entry.cell.c);
                    if let Some(extra) = entry.cell.zerowidth() {
                        line.extend(extra);
                    }
                }
            }
        }
        for line in &mut lines {
            line.truncate(line.trim_end().len());
        }
        let cursor = grid.cursor.point;
        let y = cursor.line.0 as usize + offset + 1;
        let tracking = if mode.contains(TermMode::MOUSE_MOTION) {
            "motion"
        } else if mode.contains(TermMode::MOUSE_DRAG) {
            "drag"
        } else if mode.contains(TermMode::MOUSE_REPORT_CLICK) {
            "click"
        } else {
            "off"
        };
        json!({"columns":grid.columns(),"rows":lines.len(),"lines":lines,"scroll_offset":offset,"mouse":tracking,"alternate":mode.contains(TermMode::ALT_SCREEN),"cursor":if y<=grid.screen_lines(){json!({"x":cursor.column.0+1,"y":y})}else{Value::Null}})
    }
    pub(super) fn write_input(&mut self, bytes: Vec<u8>) -> Result<Value> {
        if !self.pending_input.is_empty() {
            return Err("Terminal input queue busy");
        }
        let submit = bytes.contains(&b'\r');
        self.shell
            .input
            .try_send(bytes)
            .map_err(|_| "Terminal input queue unavailable")?;
        if submit {
            self.ready = false;
            self.exit = None;
        }
        self.term.selection = None;
        self.term.scroll_display(Scroll::Bottom);
        Ok(json!({"sent":true}))
    }
    pub(super) fn control(&mut self, name: &str, args: &Value) -> Result<Value> {
        match name {
            "shell_screen" => Ok(self.snapshot()),
            "shell_type" => {
                let text = args["text"].as_str().ok_or("Expected text")?;
                if text.is_empty()
                    || text.chars().count() > 4096
                    || text.chars().any(char::is_control)
                {
                    return Err("Send 1..4096 printable characters; use shell_key for Enter");
                }
                let mut bytes = text.as_bytes().to_vec();
                // A marker after the text distinguishes PSReadLine's echo from startup output.
                if self.ready {
                    bytes.extend_from_slice(b"\x1b[23~");
                }
                self.write_input(bytes)
            }
            "shell_key" => {
                let seq = key(
                    args["key"].as_str().ok_or("Expected key")?,
                    *self.term.mode(),
                )?;
                self.write_input(seq.repeat(count(args)?).into_bytes())
            }
            "shell_mouse" => self.mouse(args),
            _ => Err("Unknown input"),
        }
    }
    fn mouse(&mut self, a: &Value) -> Result<Value> {
        let grid = self.term.grid();
        let coord = |k: &str, max: usize| {
            a[k].as_u64()
                .filter(|v| *v >= 1 && *v <= max as u64)
                .map(|v| v as usize)
                .ok_or("Missing or out-of-bounds cell; inspect shell_screen")
        };
        let x = coord("x", grid.columns())?;
        let y = coord("y", grid.screen_lines())?;
        let action = a["action"].as_str().ok_or("Expected action")?;
        let (tx, ty) = if action == "drag" {
            (
                coord("to_x", grid.columns())?,
                coord("to_y", grid.screen_lines())?,
            )
        } else {
            (x, y)
        };
        let btn = match a.get("button").map(Value::as_str) {
            None | Some(Some("left")) => 0,
            Some(Some("middle")) => 1,
            Some(Some("right")) => 2,
            _ => return Err("Invalid button"),
        };
        let n = count(a)?;
        let mode = *self.term.mode();
        let offset = grid.display_offset();
        if !mode.intersects(TermMode::MOUSE_MODE) || offset != 0 {
            let point =
                |x: usize, y: usize| Point::new(Line(y as i32 - 1 - offset as i32), Column(x - 1));
            match action {
                "scroll_up" | "scroll_down" => {
                    self.term
                        .scroll_display(Scroll::Delta(if action == "scroll_up" {
                            3 * n as i32
                        } else {
                            -3 * n as i32
                        }))
                }
                "drag" | "double_click" if btn == 0 => {
                    let mut selection = Selection::new(
                        if action == "drag" {
                            SelectionType::Simple
                        } else {
                            SelectionType::Semantic
                        },
                        point(x, y),
                        Side::Left,
                    );
                    selection.update(point(tx, ty), Side::Right);
                    self.term.selection = Some(selection);
                    return Ok(json!({"selection":self.term.selection_to_string()}));
                }
                "click"
                    if btn == 0
                        && self.ready
                        && offset == 0
                        && y == grid.cursor.point.line.0 as usize + 1 =>
                {
                    let current = grid.cursor.point.column.0 + 1;
                    if current != x {
                        return self.write_input(
                            if x < current { b"\x1b[D" } else { b"\x1b[C" }
                                .repeat(current.abs_diff(x)),
                        );
                    }
                }
                _ => {
                    return Err(
                        "Program has no mouse tracking here; use keyboard or return to the live screen",
                    );
                }
            }
            return Ok(json!({"local":true}));
        }
        let mut bytes = Vec::new();
        match action {
            "click" | "double_click" => {
                for _ in 0..if action == "double_click" { 2 } else { 1 } {
                    bytes.extend(report(mode, btn, x, y, false)?);
                    bytes.extend(report(mode, btn, x, y, true)?);
                }
            }
            "scroll_up" | "scroll_down" => {
                bytes = report(
                    mode,
                    if action == "scroll_up" { 64 } else { 65 },
                    x,
                    y,
                    false,
                )?
                .repeat(n)
            }
            "move" if mode.contains(TermMode::MOUSE_MOTION) => {
                bytes = report(mode, 35, x, y, false)?
            }
            "drag" if mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION) => {
                bytes.extend(report(mode, btn, x, y, false)?);
                let steps = x.abs_diff(tx).max(y.abs_diff(ty));
                for i in 1..=steps {
                    let lerp = |start: usize, end: usize| (start * (steps - i) + end * i) / steps;
                    bytes.extend(report(mode, btn + 32, lerp(x, tx), lerp(y, ty), false)?);
                }
                bytes.extend(report(mode, btn, tx, ty, true)?);
            }
            _ => return Err("Unsupported action for the current mouse mode"),
        }
        self.write_input(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::Session;
    fn invoke(c: &mut Console, session: &Session, name: &str, args: Value) -> Value {
        let (tx, rx) = mpsc::channel();
        c.request(json!({"name":name,"arguments":args}), tx, &session.dir);
        let start = Instant::now();
        loop {
            if let Ok(v) = rx.try_recv() {
                return v;
            }
            assert!(start.elapsed() < Duration::from_secs(6) && c.poll(&mut false));
            thread::sleep(Duration::from_millis(12));
        }
    }
    #[test]
    fn keyboard_and_selection_feedback() {
        let s = Session::new().unwrap();
        let mut c = super::super::tests::start(&s);
        let r = invoke(&mut c, &s, "shell_type", json!({"text":"'한글' + (6 * 8)"}));
        assert!(r["screen"]["lines"].to_string().contains("6 * 8"), "{r}");
        let x = r["screen"]["cursor"]["x"].as_u64().unwrap();
        let y = r["screen"]["cursor"]["y"].as_u64().unwrap();
        let r = invoke(
            &mut c,
            &s,
            "shell_mouse",
            json!({"action":"click","x":x-1,"y":y}),
        );
        assert_eq!(r["screen"]["cursor"]["x"], x - 1, "{r}");
        invoke(&mut c, &s, "shell_key", json!({"key":"backspace"}));
        invoke(&mut c, &s, "shell_type", json!({"text":"7"}));
        let r = invoke(&mut c, &s, "shell_key", json!({"key":"enter"}));
        assert_eq!(r["exit"], 0, "{r}");
        assert!(r["output"].as_str().unwrap().contains("한글42"), "{r}");
        let row = r["screen"]["lines"]
            .as_array()
            .unwrap()
            .iter()
            .position(|l| l.as_str().unwrap().starts_with("한글42"))
            .unwrap()
            + 1;
        let r = invoke(
            &mut c,
            &s,
            "shell_mouse",
            json!({"action":"drag","x":1,"y":row,"to_x":6,"to_y":row}),
        );
        assert_eq!(r["input"]["selection"], "한글42", "{r}");
        assert!(
            invoke(
                &mut c,
                &s,
                "shell_mouse",
                json!({"action":"click","x":0,"y":1})
            )
            .get("error")
            .is_some()
        );
        assert!(
            invoke(&mut c, &s, "shell_type", json!({"text":"no\r"}))
                .get("error")
                .is_some()
        );
    }
    #[test]
    fn vt_protocol() {
        let mode = TermMode::SGR_MOUSE;
        assert_eq!(report(mode, 0, 5, 7, false).unwrap(), b"\x1b[<0;5;7M");
        assert_eq!(report(mode, 0, 5, 7, true).unwrap(), b"\x1b[<0;5;7m");
        assert_eq!(
            report(TermMode::empty(), 0, 5, 7, true).unwrap(),
            b"\x1b[M#%'"
        );
        assert_eq!(key("Ctrl+C", mode).unwrap(), "\x03");
        assert_eq!(key("backspace", mode).unwrap(), "\x7f");
        assert_eq!(key("ctrl+backspace", mode).unwrap(), "\x08");
        assert_eq!(key("ctrl+left", mode).unwrap(), "\x1b[1;5D");
        assert_eq!(key("shift+tab", mode).unwrap(), "\x1b[Z");
        assert!(key("bad", mode).is_err());
    }
}
