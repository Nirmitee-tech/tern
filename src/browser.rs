//! Opens web links from terminals: in Google Chrome when settings.json says so and it is installed, else in
//! the default browser. Tern's own pages always open in the default browser.

use std::process::{Command, Stdio};

use gpui_kit::*;
use serde_json::{Value, json};

#[cfg(windows)]
use crate::process;
use crate::settings::{LinkBrowser, Settings};
use crate::terminal::links::Url;

pub fn open(url: Url, cx: &mut App) {
    // An address to write to is for the mail app, whatever the browser.
    let chrome = url.is_web() && cx.global::<Settings>().file.open_links_in == LinkBrowser::Chrome;
    if cx.has_global::<Recorded>() {
        let opened = json!({"url": url.as_str(), "browser": if chrome { "chrome" } else { "system" }});
        return cx.global_mut::<Recorded>().0.push(opened);
    }
    if !chrome {
        return cx.open_url(url.as_str());
    }
    let task = cx.background_spawn({
        let url = url.clone();
        async move { in_chrome(&url) }
    });
    cx.spawn(async move |cx| {
        if !task.await {
            cx.update(|cx| cx.open_url(url.as_str()));
        }
    })
    .detach();
}

/// Open one of Tern's own pages (its repository, a new issue) in the default browser: the setting is for the links in
/// terminals.
pub fn open_page(url: &str, cx: &mut App) {
    if cx.has_global::<Recorded>() {
        return cx.global_mut::<Recorded>().0.push(json!({"url": url, "browser": "system"}));
    }
    cx.open_url(url);
}

/// False when Chrome isn't installed. (Only macOS has the program it runs.)
#[cfg(not(windows))]
fn in_chrome(url: &Url) -> bool {
    let mut open = Command::new("/usr/bin/open");
    open.args(["-b", "com.google.Chrome", "--", url.as_str()]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    open.status().is_ok_and(|s| s.success())
}

/// False when Chrome isn't installed. It has three places to be: for everyone, the same when it was 32-bit, and for you.
#[cfg(windows)]
fn in_chrome(url: &Url) -> bool {
    let dirs = ["ProgramFiles", "ProgramFiles(x86)", "LocalAppData"].iter().filter_map(std::env::var_os);
    let chrome = process::find("chrome", dirs.map(|dir| std::path::Path::new(&dir).join(r"Google\Chrome\Application")));
    // Not waited for: when it is the first to start, it runs until Chrome is closed.
    chrome
        .is_some_and(|chrome| Command::new(chrome).args(["--", url.as_str()]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok())
}

// ---------- tests ----------

/// In tests links are noted here, for `state` to show, and none is opened.
#[derive(Default)]
struct Recorded(Vec<Value>);

impl Global for Recorded {}

pub fn record(cx: &mut App) {
    cx.set_global(Recorded::default());
}

pub fn test_state(cx: &App) -> Value {
    cx.try_global::<Recorded>().map_or(Value::Null, |r| Value::Array(r.0.clone()))
}
