//! MCP commands target the WebView owned by the requesting tab. Never expose
//! a general CDP endpoint or accept a target ID from the client.
use crate::{
    mcp::{self, Reply},
    wide,
};
use anyhow::{Result, bail, ensure};
use serde_json::{Value, json};
use webview2_com::{
    CallDevToolsProtocolMethodCompletedHandler, Microsoft::Web::WebView2::Win32::ICoreWebView2,
};
use windows::core::PCWSTR;

pub fn tools() -> Value {
    let selector =
        json!({"type":"string","minLength":1,"description":"CSS selector in the main document"});
    let string = json!({"type":"string","maxLength":8192});
    let tool = |name: &str, description: &str, properties: Value, required: &[&str]| json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false}});
    json!({"tools":[
    tool("browser_navigate","Open an HTTP(S) URL in this tab. Use browser_wait for the destination.",json!({"url":string}),&["url"]),
    tool("browser_search","Search Google for a query in this tab.",json!({"query":string}),&["query"]),
    tool("browser_read","Read URL, title, visible text and interactive elements with CSS selectors. Optional selector scopes the result.",json!({"selector":selector}),&[]),
    tool("browser_click","Click the first matching element.",json!({"selector":selector}),&["selector"]),
    tool("browser_fill","Replace text in an input, textarea or editable element without submitting.",json!({"selector":selector,"text":string}),&["selector","text"]),
    tool("browser_key","Press a key on the focused element.",json!({"key":{"type":"string","enum":KEYS}}),&["key"]),
    tool("browser_scroll","Scroll the page vertically in pixels. Negative moves up.",json!({"pixels":{"type":"integer","minimum":-100000,"maximum":100000}}),&["pixels"]),
    tool("browser_history","Go back, forward or reload.",json!({"action":{"type":"string","enum":["back","forward","reload"]}}),&["action"]),
    tool("browser_wait","Wait until the document is ready and optional visible selector and text are present. Specify a destination condition after navigation.",json!({"selector":selector,"text":string,"timeout_ms":{"type":"integer","minimum":1,"maximum":300000,"default":45000}}),&[]),
    tool("browser_screenshot","Capture only this WebView viewport as JPEG.",json!({}),&[]),
    tool("browser_evaluate","Evaluate a JavaScript expression in this page. Return a JSON-serializable value.",json!({"expression":string}),&["expression"])
    ]})
}
const KEYS: [&str; 10] = [
    "Enter",
    "Tab",
    "Escape",
    "Backspace",
    "ArrowUp",
    "ArrowDown",
    "ArrowLeft",
    "ArrowRight",
    "Home",
    "End",
];

fn cdp(
    view: &ICoreWebView2,
    method: &str,
    params: Value,
    done: impl FnOnce(Result<Value>) + 'static,
) -> Result<()> {
    let cb = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr, data| {
        done((|| {
            hr?;
            let result: Value = serde_json::from_str(&data)?;
            if let Some(msg) = result["errorText"].as_str() {
                bail!("{msg}");
            }
            if let Some(ex) = result.get("exceptionDetails") {
                bail!(
                    "{}",
                    ex["exception"]["description"]
                        .as_str()
                        .unwrap_or("JavaScript exception")
                );
            }
            Ok(result)
        })());
        Ok(())
    }));
    unsafe {
        view.CallDevToolsProtocolMethod(
            PCWSTR(wide(method).as_ptr()),
            PCWSTR(wide(&params.to_string()).as_ptr()),
            &cb,
        )?;
    }
    Ok(())
}

fn send(reply: &Reply, result: Result<Value>) {
    let data = result.unwrap_or_else(|e| mcp::error(&e.to_string()));
    let _ = reply.send(data);
}
pub fn dispatch(view: &ICoreWebView2, req: Value, reply: Reply) -> Result<()> {
    let name = req["name"].as_str().unwrap_or_default();
    let a = &req["arguments"];
    let text = |field: &str| -> Result<&str> {
        let val = a[field]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("Missing {field}"))?;
        ensure!(
            val.chars().count() <= 8192 && (field == "text" || !val.trim().is_empty()),
            "Invalid {field}"
        );
        Ok(val)
    };
    let evaluate = name == "browser_evaluate";
    let expr = match name {
        "browser_navigate" | "browser_search" => {
            let url = if name == "browser_search" {
                crate::browser::search_url(text("query")?)
            } else {
                let url = text("url")?.trim();
                ensure!(
                    url.to_ascii_lowercase().starts_with("http://")
                        || url.to_ascii_lowercase().starts_with("https://"),
                    "Expected http:// or https://"
                );
                url.to_owned()
            };
            return cdp(view, "Page.navigate", json!({"url":url}), move |r| {
                send(&reply, r.map(|_| json!({"requested":url})))
            });
        }
        "browser_history" => {
            unsafe {
                match text("action")? {
                    "back" => view.GoBack()?,
                    "forward" => view.GoForward()?,
                    "reload" => view.Reload()?,
                    _ => bail!("Unknown history action"),
                }
            }
            send(&reply, Ok(json!({"requested":a["action"]})));
            return Ok(());
        }
        "browser_screenshot" => {
            return cdp(
                view,
                "Page.captureScreenshot",
                json!({"format":"jpeg","quality":80}),
                move |r| send(&reply, r),
            );
        }
        "browser_key" => {
            let key = text("key")?;
            let index = KEYS
                .iter()
                .position(|k| *k == key)
                .ok_or_else(|| anyhow::anyhow!("Unsupported key"))?;
            let code = [13, 9, 27, 8, 38, 40, 37, 39, 36, 35][index];
            let mut params =
                json!({"type":"keyDown","key":key,"code":key,"windowsVirtualKeyCode":code});
            if key == "Enter" {
                params["text"] = json!("\r");
            }
            let up = json!({"type":"keyUp","key":key,"code":key,"windowsVirtualKeyCode":code});
            let v = view.clone();
            return cdp(view, "Input.dispatchKeyEvent", params, move |result| {
                if let Err(e) = result {
                    send(&reply, Err(e));
                    return;
                }
                let tx = reply.clone();
                if let Err(e) = cdp(&v, "Input.dispatchKeyEvent", up, move |r| send(&tx, r)) {
                    send(&reply, Err(e));
                }
            });
        }
        "browser_evaluate" => text("expression")?.to_owned(),
        "browser_wait" | "browser_click" | "browser_fill" | "browser_scroll" | "browser_read" => {
            if matches!(name, "browser_fill" | "browser_click") || a.get("selector").is_some() {
                text("selector")?;
            }
            if name == "browser_fill" || a.get("text").is_some() {
                text("text")?;
            }
            if name == "browser_scroll" {
                ensure!(
                    a["pixels"]
                        .as_i64()
                        .is_some_and(|n| (-100000..=100000).contains(&n)),
                    "Invalid pixels"
                );
            }
            let timeout = mcp::timeout(&req)
                .ok_or_else(|| anyhow::anyhow!("Invalid timeout"))?
                .as_millis();
            format!(
                "({})({},{},{timeout})",
                include_str!("browser_tools.js"),
                json!(name),
                a
            )
        }
        _ => bail!("Unknown browser tool"),
    };
    let params = json!({"expression":expr,"awaitPromise":true,"returnByValue":true,"timeout":if name=="browser_wait"{301000}else{10000}});
    cdp(view, "Runtime.evaluate", params, move |r| {
        send(
            &reply,
            r.and_then(|mut data| {
                let value = data["result"]["value"].take();
                ensure!(
                    value.to_string().len() <= 512 * 1024,
                    "Result too large. Narrow the selector or expression."
                );
                if evaluate {
                    Ok(json!({"value":value}))
                } else {
                    Ok(value)
                }
            }),
        )
    })
}
