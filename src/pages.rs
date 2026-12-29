//! Built-in `tern://` pages. They share one stylesheet whose colours match `ui/chrome.html`.
//!
//! Templates use `__NAME__` placeholders (filled with `str::replace`) instead of `format!`,
//! so CSS and JS braces do not need escaping. Dynamic data is embedded as JSON and rendered
//! by a small script in each page.

use serde::Serialize;
use serde_json::json;

use crate::config::{Bookmark, HistoryEntry, Settings, KEY_ACTIONS};
use crate::shortcuts::Shortcut;
use crate::util::html_escape;

pub struct PageContext<'a> {
    pub dark: bool,
    pub icon_url: &'a str,
    pub font_family: &'a str,
    pub ui_scale: f64,
    pub compact: bool,
    /// Black and white, for Silent Tern.
    pub silent: bool,
    /// Colour variables of the selected custom theme (`--name:value;...`), empty for none.
    pub theme_vars: &'a str,
    /// Extra CSS of the selected custom theme for built-in pages, empty for none.
    pub theme_css: &'a str,
}

const DARK_VARS: &str = r#"
    --bg: #1f1f1f;
    --surface: #2a2a2a;
    --surface-2: #252525;
    --line: #3a3a3a;
    --line-soft: #303030;
    --text: #ebebeb;
    --muted: #a3a3a3;
    --faint: #6e6e6e;
    --hover: rgba(255, 255, 255, 0.06);
    --field: #1a1a1a;
    --field-border: #3e3e3e;
    --accent: #4c9bff;
    --accent-soft: rgba(76, 155, 255, 0.18);
    --accent-text: #ffffff;
    --link: #8bbcff;
    --danger: #ff7b6e;
    --ok: #6cc884;
    --warn: #e8a03c;
    color-scheme: dark;
"#;

const LIGHT_VARS: &str = r#"
    --bg: #f8f8f8;
    --surface: #ffffff;
    --surface-2: #f1f1f1;
    --line: #d2d2d2;
    --line-soft: #e4e4e4;
    --text: #1b1b1b;
    --muted: #5c5c5c;
    --faint: #8f8f8f;
    --hover: rgba(0, 0, 0, 0.045);
    --field: #ffffff;
    --field-border: #c2c2c2;
    --accent: #0b63d6;
    --accent-soft: rgba(11, 99, 214, 0.12);
    --accent-text: #ffffff;
    --link: #0b57c2;
    --danger: #c42b1c;
    --ok: #1e7d36;
    --warn: #a35f00;
    color-scheme: light;
"#;

const BASE_CSS: &str = r#"
  * { box-sizing: border-box; }
  .hidden { display: none !important; }
  html { font-size: calc(13px * __SCALE__); }
  body.compact { font-size: 0.93em; }
  html, body {
    margin: 0;
    min-height: 100%;
    background: var(--bg);
    color: var(--text);
    font-family: __FONT__;
    -webkit-font-smoothing: antialiased;
  }
  .ic { font-family: "Segoe Fluent Icons", "Segoe MDL2 Assets"; font-style: normal; line-height: 1; }
  button, input, select { font: inherit; color: var(--text); }
  input[type="text"], input[type="number"], input[type="search"], select {
    height: 30px;
    padding: 0 9px;
    background: var(--field);
    border: 1px solid var(--field-border);
    border-radius: 2px;
    outline: none;
  }
  select { padding-right: 4px; }
  input:focus, select:focus { border-color: var(--accent); box-shadow: 0 0 0 1px var(--accent); }
  input:disabled { opacity: 0.5; }
  input[type="checkbox"] { width: 15px; height: 15px; margin: 0; accent-color: var(--accent); }
  ::selection { background: var(--accent); color: var(--accent-text); }
  .btn {
    height: 30px;
    padding: 0 14px;
    background: var(--surface);
    border: 1px solid var(--field-border);
    border-radius: 2px;
    cursor: default;
    white-space: nowrap;
  }
  .btn:hover { background: var(--surface-2); border-color: var(--faint); }
  .btn:active { background: var(--hover); }
  .btn.primary { background: var(--accent); border-color: var(--accent); color: var(--accent-text); }
  .btn.primary:hover { filter: brightness(1.08); }
  .btn.primary:disabled { opacity: 0.45; filter: none; }
  .btn.danger { color: var(--danger); }
  .btn.danger:hover { border-color: var(--danger); }
  kbd {
    display: inline-block;
    min-width: 20px;
    padding: 1px 5px;
    border: 1px solid var(--line);
    border-bottom-width: 2px;
    border-radius: 2px;
    background: var(--surface);
    color: var(--text);
    font-family: "Cascadia Mono", Consolas, monospace;
    font-size: 0.85em;
    text-align: center;
  }
  ::-webkit-scrollbar { width: 12px; height: 12px; }
  ::-webkit-scrollbar-track { background: var(--bg); }
  ::-webkit-scrollbar-thumb { background: var(--line); border: 3px solid var(--bg); }
  ::-webkit-scrollbar-thumb:hover { background: var(--faint); }

  /* list pages (history, bookmarks) */
  .page { max-width: 920px; margin: 0 auto; padding: 28px 32px 64px; }
  .head { display: flex; align-items: center; gap: 12px; margin-bottom: 18px; }
  .head > .ic { font-size: 22px; color: var(--muted); }
  .head h1 { margin: 0; font-size: 1.45em; font-weight: 600; }
  .head .count { color: var(--faint); }
  .head .grow { flex: 1; }
  .filter { position: relative; width: 260px; }
  .filter .ic { position: absolute; left: 9px; top: 9px; color: var(--faint); font-size: 12px; }
  .filter input { width: 100%; padding-left: 28px; }
  .group {
    margin: 22px 0 6px;
    padding-bottom: 6px;
    border-bottom: 1px solid var(--line);
    color: var(--muted);
    font-size: 0.86em;
    font-weight: 600;
  }
  .list { border: 1px solid var(--line); background: var(--surface); }
  .item {
    height: 36px;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 0 6px 0 12px;
    border-bottom: 1px solid var(--line-soft);
    white-space: nowrap;
  }
  .item:last-child { border-bottom: 0; }
  .item:hover { background: var(--hover); }
  .item .time { flex: 0 0 48px; color: var(--faint); font-variant-numeric: tabular-nums; }
  .item .fav { flex: 0 0 16px; width: 16px; height: 16px; display: flex; align-items: center; justify-content: center; }
  .item .fav img { width: 16px; height: 16px; }
  .letter {
    width: 16px; height: 16px;
    display: flex; align-items: center; justify-content: center;
    background: var(--surface-2);
    border: 1px solid var(--line);
    border-radius: 2px;
    color: var(--muted);
    font-size: 9px;
    font-weight: 700;
    text-transform: uppercase;
  }
  .item .title { flex: 0 1 auto; min-width: 0; overflow: hidden; text-overflow: ellipsis; }
  .item .host { flex: 1 1 0; min-width: 0; overflow: hidden; text-overflow: ellipsis; color: var(--faint); }
  .item .x {
    flex: 0 0 auto;
    width: 26px; height: 26px;
    border: 0; border-radius: 2px;
    background: transparent;
    color: var(--muted);
    font-size: 10px;
    visibility: hidden;
  }
  .item:hover .x { visibility: visible; }
  .item .x:hover { background: var(--hover); color: var(--danger); }
  .empty { padding: 40px 0; text-align: center; color: var(--faint); }
  .empty .ic { display: block; font-size: 28px; margin-bottom: 12px; }
  .warn { color: var(--warn); }

  /* dialogs (ui/dialog.js) */
  .dlg { position: fixed; inset: 0; z-index: 20; display: flex; align-items: center; justify-content: center; background: rgba(0, 0, 0, 0.45); }
  .dlg form { width: 460px; max-width: calc(100% - 40px); max-height: calc(100% - 40px); overflow-y: auto; padding: 20px 22px; background: var(--bg); border: 1px solid var(--line); border-radius: 2px; }
  .dlg h2 { margin: 0 0 14px; font-size: 1.2em; font-weight: 600; }
  .dlg p { margin: 0 0 12px; line-height: 1.5; }
  .dlg-field { display: block; flex: 1; margin-bottom: 12px; color: var(--muted); }
  .dlg-field input, .dlg-field select { display: block; width: 100%; margin-top: 5px; }
  .dlg-row { display: flex; gap: 12px; }
  .dlg-check { display: flex; gap: 10px; margin-bottom: 12px; }
  .dlg-check small { display: block; margin-top: 2px; color: var(--faint); }
  .dlg-err { min-height: 18px; color: var(--danger); }
  .dlg-foot { display: flex; justify-content: flex-end; gap: 8px; margin-top: 8px; }
"#;

/// Shared helper script: IPC + link opening + favicon fallback.
const BASE_JS: &str = r#"
  function send(msg) { try { window.ipc.postMessage(JSON.stringify(msg)); } catch (_) {} }
  function esc(t) {
    return String(t == null ? "" : t).replace(/[&<>"']/g, function (c) {
      return ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c];
    });
  }
  function hostOf(url) { try { return new URL(url).host.replace(/^www\./, ""); } catch (_) { return url; } }
  function favHtml(url) {
    var host = hostOf(url);
    var letter = esc((host || "?").charAt(0));
    var origin = "";
    try { origin = new URL(url).origin; } catch (_) {}
    if (!/^https?:/.test(origin)) return '<span class="letter">' + letter + '</span>';
    return '<img alt="" src="' + esc(origin) + '/favicon.ico" onerror="this.outerHTML=\'<span class=letter>' + letter + '</span>\'">';
  }
  function confirmClick(button, text, run) {
    var label = button.textContent, timer = null;
    function reset() { clearTimeout(timer); timer = null; button.textContent = label; }
    button.addEventListener("click", function () {
      if (timer) { reset(); run(); return; }
      button.textContent = text;
      timer = setTimeout(reset, 3000);
    });
  }
  function open(url, newTab) { send(newTab ? { type: "new_tab", url: url } : { type: "navigate", url: url }); }
  function bindOpen(el, url) {
    el.addEventListener("click", function (e) { if (!e.target.closest("button")) open(url, e.ctrlKey || e.metaKey); });
    el.addEventListener("auxclick", function (e) { if (e.button === 1) { e.preventDefault(); open(url, true); } });
    el.addEventListener("mousedown", function (e) { if (e.button === 1) e.preventDefault(); });
  }
"#;

const DIALOG_JS: &str = include_str!("../ui/dialog.js");

/// "ctrl+shift+t" as people write it: "Ctrl+Shift+T".
fn pretty_keys(combo: &str) -> String {
    combo
        .split('+')
        .map(|key| match key {
            "plus" => "+".into(),
            "minus" => "-".into(),
            _ => key.chars().take(1).flat_map(char::to_uppercase).chain(key.chars().skip(1)).collect::<String>(),
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// Downloads, shortcuts and privacy: fixed pages that ask Tern for their data.
fn live_page(ctx: &PageContext<'_>, title: &str, body: &str) -> String {
    page(ctx, title, "", &body.replace("__BASE_JS__", BASE_JS).replace("__DIALOG_JS__", DIALOG_JS))
}

pub fn downloads_page(ctx: &PageContext<'_>) -> String {
    live_page(ctx, "Downloads", include_str!("../ui/downloads.html"))
}

pub fn shortcuts_page(ctx: &PageContext<'_>) -> String {
    live_page(ctx, "Shortcuts", include_str!("../ui/shortcuts.html"))
}

pub fn privacy_page(ctx: &PageContext<'_>) -> String {
    live_page(ctx, "Privacy", include_str!("../ui/privacy.html"))
}

pub fn silent_settings_page(ctx: &PageContext<'_>) -> String {
    let body = include_str!("../ui/silent_settings.html");
    page(ctx, "Settings", SETTINGS_CSS, &body.replace("__BASE_JS__", BASE_JS).replace("__DIALOG_JS__", DIALOG_JS))
}

/// The tutorial shows the shortcuts as they are set right now.
/// Silent Tern has its own topics in the same frame.
pub fn tutorial_page(ctx: &PageContext<'_>, settings: &Settings) -> String {
    let combo = |action: &str| pretty_keys(settings.keybindings.get(action).map_or("", String::as_str));
    let keys: Vec<_> = KEY_ACTIONS.iter().map(|(id, label)| json!({ "label": label, "combo": combo(id) })).collect();
    let frame = include_str!("../ui/tutorial.html");
    let topics = frame.split_once("<!-- topics -->").and_then(|(before, rest)| Some((before, rest.split_once("<!-- /topics -->")?)));
    let mut body = match topics.filter(|_| ctx.silent) {
        Some((before, (_, after))) => [before, include_str!("../ui/tutorial_silent.html"), after].concat(),
        None => frame.to_string(),
    };
    body = body.replace("__BASE_JS__", BASE_JS).replace("__KEYS__", &script_json(&keys));
    for (id, _) in KEY_ACTIONS {
        body = body.replace(&format!("__K_{id}__"), &html_escape(&combo(id)));
    }
    page(ctx, "Tutorial", SETTINGS_CSS, &body)
}

fn font_stack(font_family: &str) -> String {
    let custom = font_family.trim().replace(['"', '\'', ';', '{', '}'], "");
    if custom.is_empty() {
        "\"Segoe UI Variable Text\", \"Segoe UI\", system-ui, sans-serif".to_string()
    } else {
        format!("\"{custom}\", \"Segoe UI\", system-ui, sans-serif")
    }
}

fn style(ctx: &PageContext<'_>) -> String {
    let scale = ctx.ui_scale.clamp(0.75, 1.5);
    format!(
        ":root {{{}{}}}\n{}",
        if ctx.dark { DARK_VARS } else { LIGHT_VARS },
        if ctx.silent { SILENT_VARS } else { "" },
        BASE_CSS
            .replace("__SCALE__", &format!("{scale}"))
            .replace("__FONT__", &font_stack(ctx.font_family))
    )
}

/// JSON that is safe to place inside a `<script>` element.
fn script_json<T: Serialize + ?Sized>(value: &T) -> String {
    serde_json::to_string(value)
        .unwrap_or_else(|_| "null".to_string())
        .replace("</", "<\\/")
}

fn page(ctx: &PageContext<'_>, title: &str, extra_css: &str, body: &str) -> String {
    let theme = if ctx.theme_vars.is_empty() && ctx.theme_css.is_empty() {
        String::new()
    } else {
        format!(":root {{{}}}\n{}", ctx.theme_vars, ctx.theme_css)
    };
    let template = r#"<!doctype html>
<html lang="en">
<head>
<link rel="icon" href="data:,">
<meta charset="utf-8">
<meta name="color-scheme" content="__SCHEME__">
<title>__TITLE__</title>
<style>__STYLE__
__EXTRA__
__THEME__</style>
</head>
<body__BODYCLASS__>
__BODY__
</body>
</html>"#;
    template
        .replace("__SCHEME__", if ctx.dark { "dark" } else { "light" })
        .replace("__TITLE__", &html_escape(title))
        .replace("__STYLE__", &style(ctx))
        .replace("__EXTRA__", extra_css)
        .replace("__THEME__", &theme)
        .replace("__BODYCLASS__", if ctx.compact { " class=\"compact\"" } else { "" })
        .replace("__BODY__", body)
}

fn engine_name(engine: &str) -> &'static str {
    match engine {
        "google" => "Google",
        "brave" => "Brave Search",
        "custom" => "the web",
        _ => "DuckDuckGo",
    }
}

// --------------------------------------------------------------------------------------
// Start page
// --------------------------------------------------------------------------------------

const START_CSS: &str = r#"
  html, body { height: 100%; }
  body { display: flex; flex-direction: column; }
  .center { flex: 1 0 auto; width: 600px; max-width: calc(100% - 48px); margin: 0 auto; padding-top: 18vh; }
  .brand { display: flex; align-items: center; justify-content: center; gap: 14px; margin-bottom: 28px; }
  .brand img { width: 56px; height: 56px; }
  .brand span { font-size: 2em; font-weight: 600; letter-spacing: -0.5px; }
  .search {
    height: 42px;
    display: flex;
    align-items: center;
    background: var(--field);
    border: 1px solid var(--field-border);
    border-radius: 2px;
  }
  .search:hover { border-color: var(--faint); }
  .search:focus-within { border-color: var(--accent); box-shadow: 0 0 0 1px var(--accent); }
  .search .ic { width: 42px; text-align: center; color: var(--faint); font-size: 14px; }
  .search input {
    flex: 1; min-width: 0; height: 100%;
    padding: 0 12px 0 0;
    border: 0; background: transparent; box-shadow: none !important;
    font-size: 1.1em;
  }
  .label {
    margin: 36px 0 8px;
    color: var(--faint);
    font-size: 0.82em;
    font-weight: 600;
    letter-spacing: 0.6px;
    text-transform: uppercase;
  }
  .tiles { display: grid; grid-template-columns: repeat(4, 1fr); gap: 6px; }
  .tile {
    height: 34px;
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 0 10px;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 2px;
    white-space: nowrap;
    overflow: hidden;
  }
  .tile:hover { border-color: var(--faint); background: var(--surface-2); }
  .tile .fav { flex: 0 0 16px; display: flex; }
  .tile .fav img { width: 16px; height: 16px; }
  .tile span.t { overflow: hidden; text-overflow: ellipsis; }
  .tile.add { justify-content: center; background: transparent; border-style: dashed; color: var(--faint); }
  .label { display: flex; }
  .label a { margin-left: auto; text-transform: none; letter-spacing: 0; font-weight: 400; cursor: default; }
  .label a:hover { color: var(--text); text-decoration: underline; }
  .foot {
    flex: 0 0 auto;
    display: flex;
    justify-content: center;
    flex-wrap: wrap;
    gap: 6px 18px;
    padding: 14px 20px;
    border-top: 1px solid var(--line-soft);
    color: var(--faint);
    font-size: 0.88em;
  }
  .foot a { color: var(--muted); text-decoration: none; cursor: default; }
  .foot a:hover { color: var(--text); text-decoration: underline; }
  .foot .sep { flex: 1 1 auto; }
"#;

pub fn start_page(
    ctx: &PageContext<'_>,
    search_engine: &str,
    bookmarks: &[Bookmark],
    shortcuts: &[Shortcut],
) -> String {
    let items: Vec<_> = bookmarks.iter().take(8).map(|b| json!({ "url": b.url, "title": b.title })).collect();

    let body = r#"
<div class="center">
  <div class="brand"><img src="__ICON__" alt=""><span>Tern</span></div>
  <div class="search">
    <span class="ic">&#xE721;</span>
    <input id="q" type="text" autocomplete="off" spellcheck="false" placeholder="Search __ENGINE__ or type an address">
  </div>
  <div id="shortcuts"></div>
  <div id="tiles-wrap"></div>
</div>
<div class="foot">
  <span><kbd>Ctrl+L</kbd> address bar</span>
  <span><kbd>H</kbd> <kbd>L</kbd> back / forward</span>
  <span class="sep"></span>
  <a data-nav="tern://privacy">Privacy</a>
  <a data-nav="tern://tutorial">Tutorial</a>
</div>
<script>
(function () {
  "use strict";
  __BASE_JS__
  var ITEMS = __ITEMS__;
  var wrap = document.getElementById("tiles-wrap");
  if (ITEMS.length) {
    var html = '<div class="label">Bookmarks</div><div class="tiles">';
    ITEMS.forEach(function (it, i) {
      html += '<div class="tile" data-i="' + i + '" title="' + esc(it.url) + '"><span class="fav">' +
        favHtml(it.url) + '</span><span class="t">' + esc(it.title || hostOf(it.url)) + '</span></div>';
    });
    wrap.innerHTML = html + '</div>';
    Array.prototype.forEach.call(wrap.querySelectorAll(".tile"), function (el) {
      bindOpen(el, ITEMS[Number(el.getAttribute("data-i"))].url);
    });
  }
  // Shortcuts, in the order of tern://shortcuts.
  var CUTS = __SHORTCUTS__, cuts = document.getElementById("shortcuts");
  cuts.innerHTML = '<div class="label">Shortcuts<a data-nav="tern://shortcuts">Manage</a></div><div class="tiles">' + CUTS.map(function (it, i) {
    var icon = it.icon ? '<img alt="" src="' + esc(it.icon) + '" onerror="this.remove()">' : favHtml(it.url);
    return '<div class="tile" data-i="' + i + '" title="' + esc(it.url) + '"><span class="fav">' + icon + '</span><span class="t">' + esc(it.name) + '</span></div>';
  }).join("") + '<div class="tile add">+ Add shortcut</div></div>';
  Array.prototype.forEach.call(cuts.querySelectorAll("[data-i]"), function (el) {
    bindOpen(el, CUTS[Number(el.getAttribute("data-i"))].url);
  });
  cuts.querySelector(".add").addEventListener("click", function () { send({ type: "add_shortcut" }); });
  var input = document.getElementById("q");
  input.addEventListener("keydown", function (e) {
    if (e.key === "Enter") {
      e.preventDefault();
      var v = input.value.trim();
      if (v) { send({ type: "navigate", url: v }); input.value = ""; }
    } else if (e.key === "Escape") {
      input.blur();
    }
  });
  document.querySelectorAll("[data-nav]").forEach(function (a) {
    a.addEventListener("click", function () { open(a.getAttribute("data-nav"), false); });
  });
  window.addEventListener("load", function () { input.focus(); });
})();
</script>"#
        .replace("__ICON__", ctx.icon_url)
        .replace("__ENGINE__", engine_name(search_engine))
        .replace("__BASE_JS__", BASE_JS)
        .replace("__SHORTCUTS__", &script_json(&shortcuts[..shortcuts.len().min(15)]))
        .replace("__ITEMS__", &script_json(&items));
    page(ctx, "Start", START_CSS, &body)
}

// --------------------------------------------------------------------------------------
// Silent Tern
// --------------------------------------------------------------------------------------

const SILENT_VARS: &str = r#"
    --bg: #0c0c0c; --surface: #151515; --surface-2: #1c1c1c; --line: #333333; --line-soft: #242424;
    --text: #f2f2f2; --muted: #a0a0a0; --faint: #7a7a7a; --field: #000000; --field-border: #4a4a4a;
    --accent: #f2f2f2; --accent-soft: rgba(255, 255, 255, 0.14); --accent-text: #000000; --link: #f2f2f2;
"#;

const SILENT_CSS: &str = r#"
  .center { width: 640px; max-width: calc(100% - 48px); margin: 0 auto; padding: 12vh 0 40px; }
  .brand { display: flex; align-items: center; gap: 16px; margin-bottom: 26px; }
  .brand img { width: 52px; height: 52px; }
  .brand h1 { margin: 0; font-size: 1.9em; font-weight: 600; }
  .brand p { margin: 2px 0 0; color: var(--muted); }
  .search { height: 42px; display: flex; align-items: center; background: var(--field); border: 1px solid var(--field-border); }
  .search:focus-within { border-color: var(--accent); }
  .search .ic { width: 42px; text-align: center; color: var(--faint); font-size: 14px; }
  .search input { flex: 1; min-width: 0; height: 100%; padding: 0 12px 0 0; border: 0; background: transparent; box-shadow: none !important; font-size: 1.1em; }
  #tor { margin-top: 10px; display: flex; align-items: center; gap: 12px; color: var(--muted); }
  #bar { flex: 1; height: 2px; background: var(--line); }
  #fill { height: 100%; width: 0; background: var(--text); }
  #tor.ready #bar { display: none; }
  #tor.ready { color: var(--text); }
  .cols { display: grid; grid-template-columns: 1fr 1fr; gap: 28px; margin-top: 34px; }
  h2 { margin: 0 0 8px; font-size: 0.9em; font-weight: 600; color: var(--muted); }
  table { width: 100%; border-collapse: collapse; }
  td { padding: 6px 0; border-bottom: 1px solid var(--line-soft); vertical-align: top; }
  td:first-child { width: 90px; color: var(--faint); }
  ul { margin: 0; padding: 0; list-style: none; }
  li { padding: 6px 0; border-bottom: 1px solid var(--line-soft); }
  .foot { margin-top: 26px; color: var(--faint); line-height: 1.6; }
  .foot a { color: var(--text); text-decoration: underline; cursor: default; }
  .direct { margin: 26px 0 0; padding: 10px 14px; border: 1px solid var(--text); overflow-wrap: anywhere; }
"#;

/// Start page of Silent Tern: connection state and what websites get to see.
pub fn silent_page(
    ctx: &PageContext<'_>,
    search_engine: &str,
    identity: &[(&str, String)],
    tor: &serde_json::Value,
    direct: &[&str],
) -> String {
    let exceptions = if direct.is_empty() {
        String::new()
    } else {
        format!(
            "<p class=\"direct\">These website exceptions use your normal connection and see your real IP address: <b>{}</b></p>",
            html_escape(&direct.join(", "))
        )
    };
    let rows: String = identity
        .iter()
        .map(|(label, value)| format!("<tr><td>{}</td><td>{}</td></tr>", html_escape(label), html_escape(value)))
        .collect();
    let body = r#"
<div class="center">
  <div class="brand"><img src="__ICON__" alt=""><div><h1>Silent Tern</h1><p>Nothing here is saved. Close the window and it never happened.</p></div></div>
  <div class="search"><span class="ic">&#xE721;</span>
    <input id="q" type="text" autocomplete="off" spellcheck="false" placeholder="Search __ENGINE__ or type an address"></div>
  <div id="tor"><span id="tor-text"></span><div id="bar"><div id="fill"></div></div></div>
  <div class="cols">
    <div><h2>What websites get to see</h2><table>__ROWS__</table></div>
    <div><h2>Switched off here</h2><ul>
      <li>History, bookmarks, cookies after closing</li>
      <li>Camera, microphone, location, notifications</li>
      <li>Unencrypted websites, and downloads until you allow them</li>
      <li>Bookmarks, passwords and Tern Assistant</li>
    </ul></div>
  </div>
  __EXCEPTIONS__
  <div class="foot">Your real IP address is hidden by the Tor network, so pages load slower and some sites show extra checks.
    If you log in somewhere, that site still knows who you are. You get a new identity every time you open Silent Tern.
    <br><a data-nav="tern://settings">Settings</a> &nbsp; <a data-nav="tern://tutorial">Tutorial</a></div>
</div>
<script>
(function () {
  "use strict";
  __BASE_JS__
  var box = document.getElementById("tor");
  window.ternTor = function (t) {
    if (!t) return;
    box.className = t.phase;
    document.getElementById("tor-text").textContent =
      t.detail + (t.phase === "connect" || t.phase === "download" ? " " + t.progress + "%" : "");
    document.getElementById("fill").style.width = t.progress + "%";
    document.getElementById("bar").style.display = t.phase === "error" ? "none" : "";
  };
  window.ternTor(__TOR__);
  document.querySelectorAll("[data-nav]").forEach(function (a) {
    a.addEventListener("click", function () { open(a.getAttribute("data-nav"), false); });
  });
  var input = document.getElementById("q");
  input.addEventListener("keydown", function (e) {
    var v = input.value.trim();
    if (e.key === "Enter" && v) { e.preventDefault(); send({ type: "navigate", url: v }); }
    else if (e.key === "Escape") input.blur();
  });
  window.addEventListener("load", function () { input.focus(); });
})();
</script>"#
        .replace("__ICON__", ctx.icon_url)
        .replace("__ENGINE__", engine_name(search_engine))
        .replace("__ROWS__", &rows)
        .replace("__EXCEPTIONS__", &exceptions)
        .replace("__BASE_JS__", BASE_JS)
        .replace("__TOR__", &script_json(tor));
    page(ctx, "Silent Tern", SILENT_CSS, &body)
}

// --------------------------------------------------------------------------------------
// Settings
// --------------------------------------------------------------------------------------

const SETTINGS_CSS: &str = r#"
  .layout { display: flex; min-height: 100vh; }
  .side {
    flex: 0 0 220px;
    position: sticky;
    top: 0;
    height: 100vh;
    display: flex;
    flex-direction: column;
    padding: 24px 0 16px;
    background: var(--surface-2);
    border-right: 1px solid var(--line);
  }
  .side .title { display: flex; align-items: center; gap: 10px; padding: 0 20px 20px; font-size: 1.3em; font-weight: 600; }
  .side .title .ic { font-size: 18px; color: var(--muted); }
  .side button.nav {
    display: flex; align-items: center; gap: 12px;
    width: 100%; height: 34px;
    padding: 0 20px;
    border: 0; background: transparent;
    text-align: left; color: var(--muted);
  }
  .side button.nav .ic { width: 16px; font-size: 13px; }
  .side button.nav:hover { background: var(--hover); color: var(--text); }
  .side button.nav.on { color: var(--text); background: var(--accent-soft); box-shadow: inset 3px 0 0 var(--accent); }
  .side { overflow-y: auto; }
  .side button.nav { flex: 0 0 auto; }
  section h3 { margin: 18px 0 4px; font-size: 1em; font-weight: 600; scroll-margin-top: 20px; }
  section h3 + p { margin: 0 0 10px; color: var(--muted); line-height: 1.5; }
  .none { padding: 18px 16px; color: var(--faint); }
  .under { display: flex; align-items: center; gap: 10px; margin-top: 10px; }
  .under input { width: 260px; }
  .tag { margin-left: 6px; padding: 0 6px; border: 1px solid var(--accent); border-radius: 2px; color: var(--link); font-size: 0.85em; }
  .onoff { display: flex; align-items: center; gap: 6px; }
  #dl-dir { color: var(--text); user-select: text; overflow-wrap: anywhere; }
  #dl-problem { color: var(--danger); }
  .site { border-bottom: 1px solid var(--line-soft); padding: 10px 16px; }
  .site:last-child { border-bottom: 0; }
  .site summary { cursor: default; }
  .site summary span { margin-left: 12px; color: var(--faint); font-size: 0.92em; }
  .perm-grid { display: grid; grid-template-columns: 1fr 1fr; gap: 8px 28px; margin: 12px 0; }
  .perm-grid label { display: flex; align-items: center; justify-content: space-between; gap: 10px; color: var(--muted); }
  .perm-grid select { width: 100px; }
  .side .path {
    margin-top: auto;
    padding: 0 20px;
    color: var(--faint);
    font-size: 0.8em;
    word-break: break-all;
    user-select: text;
  }
  main { flex: 1; min-width: 0; padding: 24px 40px 110px; }
  .inner { max-width: 760px; }
  section { margin-bottom: 34px; scroll-margin-top: 20px; }
  section h2 { margin: 0 0 4px; font-size: 1.15em; font-weight: 600; }
  section > p { margin: 0 0 12px; color: var(--muted); }
  .card { background: var(--surface); border: 1px solid var(--line); }
  .set {
    display: flex;
    align-items: center;
    gap: 24px;
    min-height: 54px;
    padding: 10px 16px;
    border-bottom: 1px solid var(--line-soft);
  }
  .set:last-child { border-bottom: 0; }
  .set .txt { flex: 1; min-width: 0; }
  .set .txt label { display: block; }
  .set .txt small { display: block; margin-top: 2px; color: var(--faint); font-size: 0.9em; }
  .set .ctl { flex: 0 0 auto; display: flex; align-items: center; gap: 8px; }
  .set .ctl select { width: 220px; }
  .set .ctl input[type="text"] { width: 300px; }
  .set .ctl input[type="number"] { width: 110px; }
  .set .ctl .unit { color: var(--faint); }
  .set.sub { padding-left: 32px; }
  .keys { width: 100%; border-collapse: collapse; }
  .keys th {
    padding: 8px 16px;
    border-bottom: 1px solid var(--line);
    color: var(--faint);
    font-size: 0.82em;
    font-weight: 600;
    text-align: left;
    text-transform: uppercase;
    letter-spacing: 0.5px;
  }
  .keys td { padding: 5px 16px; border-bottom: 1px solid var(--line-soft); }
  .keys tr:last-child td { border-bottom: 0; }
  .keys td.id { color: var(--faint); font-family: "Cascadia Mono", Consolas, monospace; font-size: 0.86em; }
  .keys input { width: 180px; font-family: "Cascadia Mono", Consolas, monospace; }
  .keys input.changed { border-color: var(--accent); }
  .note { margin-top: 10px; color: var(--faint); font-size: 0.9em; line-height: 1.9; }
  .savebar {
    position: fixed;
    left: 220px; right: 0; bottom: 0;
    height: 52px;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 0 40px;
    background: var(--surface-2);
    border-top: 1px solid var(--line);
  }
  .savebar .msg { flex: 1; color: var(--muted); }
  .savebar .msg.ok { color: var(--ok); }
"#;

pub fn settings_page(ctx: &PageContext<'_>, settings: &Settings, config_dir: &str) -> String {
    let defaults = crate::config::default_keybindings();
    let keys: Vec<_> = KEY_ACTIONS
        .iter()
        .map(|(action, label)| {
            json!({
                "action": action,
                "label": label,
                "default": defaults.get(*action).cloned().unwrap_or_default(),
            })
        })
        .collect();

    let body = r#"
<div class="layout">
  <nav class="side">
    <div class="title"><span class="ic">&#xE713;</span>Settings</div>
    <button class="nav on" data-sec="appearance"><span class="ic">&#xE790;</span>Appearance</button>
    <button class="nav" data-sec="themes"><span class="ic">&#xE7C3;</span>Themes</button>
    <button class="nav" data-sec="search"><span class="ic">&#xE721;</span>Search and startup</button>
    <button class="nav" data-sec="tabs"><span class="ic">&#xE8A9;</span>Tabs and memory</button>
    <button class="nav" data-sec="privacy"><span class="ic">&#xE72E;</span>Privacy</button>
    <button class="nav" data-sec="downloads"><span class="ic">&#xE896;</span>Downloads</button>
    <button class="nav" data-sec="permissions"><span class="ic">&#xE8D7;</span>Permissions</button>
    <button class="nav" data-sec="silent"><span class="ic">&#xE727;</span>Silent Tern</button>
    <button class="nav" data-sec="profiles"><span class="ic">&#xE77B;</span>Profiles</button>
    <button class="nav" data-sec="keys"><span class="ic">&#xE765;</span>Keyboard</button>
    <div class="path" title="Settings folder">__CONFIG_DIR__</div>
  </nav>
  <main><div class="inner">
    <section id="appearance">
      <h2>Appearance</h2>
      <p>How the Tern window and its own pages look. Websites keep their own styles.</p>
      <div class="card">
        <div class="set"><div class="txt"><label for="theme">Theme</label><small>System follows the Windows light/dark setting.</small></div>
          <div class="ctl"><select id="theme"><option value="system">System</option><option value="light">Light</option><option value="dark">Dark</option></select></div></div>
        <div class="set"><div class="txt"><label for="font_family">Interface font</label><small>Leave empty for Segoe UI.</small></div>
          <div class="ctl"><input id="font_family" type="text" spellcheck="false" placeholder="Segoe UI"></div></div>
        <div class="set"><div class="txt"><label for="ui_scale">Interface scale</label><small>From 0.75 to 1.5.</small></div>
          <div class="ctl"><input id="ui_scale" type="number" min="0.75" max="1.5" step="0.05"></div></div>
        <div class="set"><div class="txt"><label for="compact_mode">Compact mode</label><small>Shorter tab, tool and status bars.</small></div>
          <div class="ctl"><input id="compact_mode" type="checkbox"></div></div>
        <div class="set"><div class="txt"><label for="show_scrollbars">Show scrollbars</label><small>Off: pages scroll with the mouse wheel only. Turn on to always see a scrollbar.</small></div>
          <div class="ctl"><input id="show_scrollbars" type="checkbox"></div></div>
      </div>
    </section>

    <section id="search">
      <h2>Search and startup</h2>
      <p>What the address bar does with text that is not an address.</p>
      <div class="card">
        <div class="set"><div class="txt"><label for="search_engine">Search engine</label></div>
          <div class="ctl"><select id="search_engine"><option value="duckduckgo">DuckDuckGo</option><option value="google">Google</option><option value="brave">Brave Search</option><option value="custom">Custom</option></select></div></div>
        <div class="set sub" id="custom-row"><div class="txt"><label for="custom_search_url">Custom search URL</label><small>Use {query} or %s where the search text goes.</small></div>
          <div class="ctl"><input id="custom_search_url" type="text" spellcheck="false" placeholder="https://example.com/?q={query}"></div></div>
        <div class="set"><div class="txt"><label for="homepage">Homepage</label><small>Opened by the Home button and in new tabs.</small></div>
          <div class="ctl"><input id="homepage" type="text" spellcheck="false" placeholder="tern://start"></div></div>
        <div class="set"><div class="txt"><label for="restore_session">Restore tabs on startup</label><small>Reopen the tabs from the last session.</small></div>
          <div class="ctl"><input id="restore_session" type="checkbox"></div></div>
        <div class="set"><div class="txt"><label for="show_tutorial">Open the tutorial on startup</label><small>A second tab next to the start page. It is always at tern://tutorial.</small></div>
          <div class="ctl"><input id="show_tutorial" type="checkbox"></div></div>
      </div>
    </section>

    <section id="tabs">
      <h2>Tabs and memory</h2>
      <p>Background tabs first sleep, then they are unloaded to save memory. Pinned tabs do neither.</p>
      <div class="card">
        <div class="set"><div class="txt"><label for="sleep_timeout_secs">Put inactive tabs to sleep after</label><small>The page stays exactly as it is, but its scripts pause. 0 turns this off.</small></div>
          <div class="ctl"><input id="sleep_timeout_secs" type="number" min="0" max="86400" step="30"><span class="unit">seconds</span></div></div>
        <div class="set"><div class="txt"><label for="suspend_timeout_secs">Unload inactive tabs after</label><small>Loads again when you return, at the same place. Tabs with text you typed stay loaded. 0 keeps every tab loaded.</small></div>
          <div class="ctl"><input id="suspend_timeout_secs" type="number" min="0" max="86400" step="30"><span class="unit">seconds</span></div></div>
        <div class="set"><div class="txt"><label for="keep_audio_tabs">Keep tabs playing audio loaded</label><small>Music and video keep playing in the background.</small></div>
          <div class="ctl"><input id="keep_audio_tabs" type="checkbox"></div></div>
        <div class="set"><div class="txt"><label>Memory use</label><small>What every part of Tern uses right now.</small></div>
          <div class="ctl"><button class="btn" data-nav="tern://memory">Open</button></div></div>
      </div>
    </section>

    <section id="privacy">
      <h2>Privacy</h2>
      <p>Browsing data is stored only on this computer.</p>
      <div class="card">
        <div class="set"><div class="txt"><label for="block_trackers">Block common trackers</label><small>Stops requests to well-known ad and analytics hosts made by page scripts.</small></div>
          <div class="ctl"><input id="block_trackers" type="checkbox"></div></div>
        <div class="set"><div class="txt"><label for="captcha_helper">Auto-tick CAPTCHA boxes</label><small>Clicks the "I am human" box in Cloudflare Turnstile, Google reCAPTCHA and hCaptcha when it shows up. It cannot solve picture puzzles.</small></div>
          <div class="ctl"><input id="captcha_helper" type="checkbox"></div></div>
        <div class="set"><div class="txt"><label>Privacy dashboard</label><small>Blocked trackers, cookies and storage of every website.</small></div>
          <div class="ctl"><button class="btn" data-nav="tern://privacy">Open</button></div></div>
        <div class="set"><div class="txt"><label>Browsing data</label><small>Cache, cookies and site storage. You will be signed out of websites.</small></div>
          <div class="ctl"><button class="btn danger" data-clear="cache">Clear browsing data</button></div></div>
        <div class="set"><div class="txt"><label>History</label><small>Pages you visited, used for address bar suggestions.</small></div>
          <div class="ctl"><button class="btn" data-nav="tern://history">Open</button><button class="btn danger" data-clear="history">Clear history</button></div></div>
        <div class="set"><div class="txt"><label>Saved passwords</label><small>Logins in an encrypted vault with one master password. Filled in automatically while unlocked.</small></div>
          <div class="ctl"><button class="btn" data-nav="tern://passwords">Open Tern Passwords</button></div></div>
        <div class="set"><div class="txt"><label>Tern updates</label><small>Version __VERSION__. New versions come from GitHub and install themselves.</small></div>
          <div class="ctl"><button class="btn" data-nav="tern://update">Check for updates</button></div></div>
      </div>
    </section>

    <div id="live">
    <section id="themes">
      <h2>Themes</h2>
      <p>Custom themes restyle the window and built-in pages. They are visual only: a theme cannot run code or load anything from the internet. The guide <b>THEMES.md</b> in the Tern repository explains every field.</p>
      <div class="card">
        <div class="set"><div class="txt"><label for="theme-custom">Custom theme</label><small id="themes-note"></small></div>
          <div class="ctl"><select id="theme-custom"></select><button class="btn" data-do="themes-refresh">Refresh</button></div></div>
        <div class="set"><div class="txt"><label>Themes folder</label><small id="themes-dir"></small><small id="themes-errors"></small></div>
          <div class="ctl"><button class="btn" data-do="themes-open">Open folder</button></div></div>
      </div>
    </section>

    <section id="downloads">
      <h2>Downloads</h2>
      <p>Changes here and in the next three sections apply at once.</p>
      <div class="card">
        <div class="set"><div class="txt"><label>Download location</label><small id="dl-dir"></small><small id="dl-problem"></small></div>
          <div class="ctl"><button class="btn primary" data-do="dl-choose">Change</button><button class="btn" id="dl-reset" data-do="dl-reset">Restore default</button></div></div>
        <div class="set"><div class="txt"><label>Download list</label><small>Files you already downloaded stay where they are when you change the location.</small></div>
          <div class="ctl"><button class="btn" data-do="dl-open">Open</button></div></div>
      </div>
    </section>

    <section id="permissions">
      <h2>Permissions</h2>
      <p>What each website may do. Everything that is not listed here asks first.</p>
      <div class="card" id="perm-list"></div>
      <div class="under"><button class="btn primary" data-do="perm-add">Add website</button><input id="perm-filter" type="search" placeholder="Search websites" spellcheck="false"></div>
    </section>

    <section id="silent">
      <h2>Silent Tern</h2>
      <p>The window that browses through Tor and keeps nothing. This window closes when it opens.</p>
      <div class="card">
        <div class="set"><div class="txt"><label>Open Silent Tern</label></div>
          <div class="ctl"><button class="btn" data-do="silent">Open</button></div></div>
        <div class="set"><div class="txt"><label>Silent Tern settings</label><small>Website exceptions, downloads, trackers and more are in Silent Tern itself.</small></div>
          <div class="ctl"><button class="btn" data-do="silent-settings">Open in Silent Tern</button></div></div>
      </div>
    </section>

    <section id="profiles">
      <h2>Profiles</h2>
      <p>Each profile has its own history, bookmarks, shortcuts, cookies, website storage, permissions, settings, password vault and tabs.</p>
      <div class="card" id="pr-list"></div>
      <div class="under"><button class="btn primary" data-do="pr-add">New profile</button></div>
    </section>
    </div>

    <section id="keys">
      <h2>Keyboard</h2>
      <p>Shortcuts work in pages and in the browser window.</p>
      <div class="card">
        <table class="keys"><thead><tr><th>Action</th><th>Id</th><th>Shortcut</th></tr></thead><tbody id="key-rows"></tbody></table>
      </div>
      <div class="note">
        Write shortcuts like <kbd>ctrl+t</kbd>, <kbd>alt+left</kbd>, <kbd>ctrl+shift+t</kbd>. Clear a field to restore its default.<br>
        Always available outside text fields: <kbd>H</kbd> / <kbd>L</kbd> back / forward, <kbd>yy</kbd> copy URL.
        <kbd>Ctrl+L</kbd> address bar, <kbd>Ctrl+F</kbd> find, <kbd>Ctrl+R</kbd> reload.
      </div>
    </section>
  </div></main>
</div>
<div class="savebar">
  <span class="msg" id="msg"></span>
  <button class="btn" id="revert" disabled>Revert</button>
  <button class="btn primary" id="save" disabled>Save changes</button>
</div>
<script>
(function () {
  "use strict";
  __BASE_JS__
  var S = __SETTINGS__;
  var KEYS = __KEYS__;
  var FIELDS = ["theme", "font_family", "ui_scale", "compact_mode", "search_engine", "custom_search_url",
    "homepage", "restore_session", "sleep_timeout_secs", "suspend_timeout_secs", "keep_audio_tabs", "block_trackers", "show_scrollbars", "captcha_helper", "show_tutorial"];
  var $ = function (id) { return document.getElementById(id); };
  var msg = $("msg");
  var msgTimer = null;

  var rows = "";
  KEYS.forEach(function (k) {
    rows += "<tr><td>" + esc(k.label) + '</td><td class="id">' + esc(k.action) +
      '</td><td><input type="text" spellcheck="false" data-key="' + esc(k.action) +
      '" placeholder="' + esc(k.default) + '"></td></tr>';
  });
  $("key-rows").innerHTML = rows;

  function load() {
    FIELDS.forEach(function (f) {
      var el = $(f);
      if (el.type === "checkbox") el.checked = !!S[f]; else el.value = S[f] == null ? "" : S[f];
    });
    document.querySelectorAll("[data-key]").forEach(function (inp) {
      inp.value = (S.keybindings || {})[inp.getAttribute("data-key")] || "";
    });
    syncCustom();
    markDirty(false);
  }

  function collect() {
    var out = {};
    FIELDS.forEach(function (f) {
      var el = $(f);
      out[f] = el.type === "checkbox" ? el.checked : el.value;
    });
    var scale = parseFloat(out.ui_scale);
    out.ui_scale = isFinite(scale) ? Math.min(1.5, Math.max(0.75, scale)) : 1;
    ["sleep_timeout_secs", "suspend_timeout_secs"].forEach(function (f) {
      var t = parseInt(out[f], 10);
      out[f] = isFinite(t) && t > 0 ? t : 0;
    });
    out.keybindings = {};
    document.querySelectorAll("[data-key]").forEach(function (inp) {
      out.keybindings[inp.getAttribute("data-key")] = inp.value.trim().toLowerCase();
    });
    return out;
  }

  function syncCustom() {
    var custom = $("search_engine").value === "custom";
    $("custom_search_url").disabled = !custom;
    $("custom-row").style.display = custom ? "" : "none";
  }

  function say(text, ok) {
    msg.textContent = text;
    msg.className = "msg" + (ok ? " ok" : "");
    clearTimeout(msgTimer);
    if (ok) msgTimer = setTimeout(function () { msg.textContent = ""; }, 2500);
  }

  function markDirty(dirty) {
    $("save").disabled = !dirty;
    $("revert").disabled = !dirty;
    if (dirty) say("You have unsaved changes.", false);
    document.querySelectorAll("[data-key]").forEach(function (inp) {
      var orig = (S.keybindings || {})[inp.getAttribute("data-key")] || "";
      inp.classList.toggle("changed", inp.value.trim().toLowerCase() !== orig);
    });
  }

  document.addEventListener("input", function (e) { if (e.target.closest("main") && !e.target.closest('#live')) markDirty(true); });
  document.addEventListener("change", function (e) {
    if (e.target.id === "search_engine") syncCustom();
    if (e.target.closest("main") && !e.target.closest('#live')) markDirty(true);
  });
  $("revert").addEventListener("click", function () { load(); say("", false); });
  $("save").addEventListener("click", function () {
    var next = collect();
    send({ type: "settings_save", settings: next });
    // Keep the page in sync with what Rust will store (empty shortcuts fall back to defaults).
    KEYS.forEach(function (k) { if (!next.keybindings[k.action]) next.keybindings[k.action] = k.default; });
    S = next;
    load();
    say("Saved.", true);
  });
  document.addEventListener("keydown", function (e) {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s" && !$("save").disabled) {
      e.preventDefault();
      $("save").click();
    }
  });

  document.querySelectorAll("[data-clear]").forEach(function (b) {
    var what = b.getAttribute("data-clear") === "history" ? "your history" : "cache, cookies and site storage";
    confirmClick(b, "Click again to clear", function () {
      send({ type: "clear", target: b.getAttribute("data-clear") });
      say("Cleared " + what + ".", true);
    });
  });
  document.querySelectorAll("[data-nav]").forEach(function (b) {
    b.addEventListener("click", function () { open(b.getAttribute("data-nav"), false); });
  });

  __DIALOG_JS__
  __LIVE_JS__

  // Sidebar: scroll to a section, highlight the section in view.
  var navs = Array.prototype.slice.call(document.querySelectorAll("button.nav"));
  navs.forEach(function (b) {
    b.addEventListener("click", function () {
      $(b.getAttribute("data-sec")).scrollIntoView({ block: "start" });
    });
  });
  function syncNav() {
    var current = navs[0];
    navs.forEach(function (b) {
      if ($(b.getAttribute("data-sec")).getBoundingClientRect().top < 120) current = b;
    });
    if (window.innerHeight + window.scrollY >= document.body.scrollHeight - 2) current = navs[navs.length - 1];
    navs.forEach(function (b) { b.classList.toggle("on", b === current); });
  }
  window.addEventListener("scroll", syncNav, { passive: true });

  load();
})();
</script>"#
        .replace("__CONFIG_DIR__", &html_escape(config_dir))
        .replace("__VERSION__", env!("CARGO_PKG_VERSION"))
        .replace("__BASE_JS__", BASE_JS)
        .replace("__KEYS__", &script_json(&keys))
        .replace("__DIALOG_JS__", DIALOG_JS)
        .replace("__LIVE_JS__", include_str!("../ui/settings_live.js"))
        .replace("__SETTINGS__", &script_json(settings));
    page(ctx, "Settings", SETTINGS_CSS, &body)
}

// --------------------------------------------------------------------------------------
// History
// --------------------------------------------------------------------------------------

pub fn history_page(ctx: &PageContext<'_>, history: &[HistoryEntry]) -> String {
    let entries: Vec<_> = history
        .iter()
        .map(|h| json!({ "url": h.url, "title": h.title, "time": h.time }))
        .collect();
    let body = r#"
<div class="page">
  <div class="head">
    <span class="ic">&#xE81C;</span>
    <h1>History</h1>
    <span class="count" id="count"></span>
    <span class="grow"></span>
    <div class="filter"><span class="ic">&#xE721;</span><input id="filter" type="search" placeholder="Search history" spellcheck="false"></div>
    <button class="btn danger" id="clear">Clear history</button>
  </div>
  <div id="out"></div>
</div>
<script>
(function () {
  "use strict";
  __BASE_JS__
  var ALL = __ENTRIES__;
  var out = document.getElementById("out");
  var filter = document.getElementById("filter");
  document.getElementById("count").textContent = ALL.length + (ALL.length === 1 ? " page" : " pages");

  function dayLabel(d) {
    var today = new Date(); today.setHours(0, 0, 0, 0);
    var day = new Date(d); day.setHours(0, 0, 0, 0);
    var diff = Math.round((today - day) / 86400000);
    if (diff === 0) return "Today";
    if (diff === 1) return "Yesterday";
    return d.toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long", year: "numeric" });
  }

  function render() {
    var q = filter.value.trim().toLowerCase();
    var list = ALL.filter(function (h) {
      return !q || (h.url + " " + h.title).toLowerCase().indexOf(q) !== -1;
    });
    if (!list.length) {
      out.innerHTML = '<div class="empty"><span class="ic">&#xE81C;</span>' +
        (q ? "Nothing matches \u201c" + esc(q) + "\u201d." : "Pages you visit will show up here.") + '</div>';
      return;
    }
    var html = "", lastDay = "", open = false;
    function row(h, time) {
      return '<div class="item" data-url="' + esc(h.url) + '" title="' + esc(h.url) + '">' +
        '<span class="time">' + esc(time) + '</span><span class="fav">' + favHtml(h.url) + '</span>' +
        '<span class="title">' + esc(h.title || h.url) + '</span><span class="host">' + esc(hostOf(h.url)) + '</span></div>';
    }
    function clock(h) {
      return h.time ? new Date(h.time * 1000).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" }) : "";
    }
    if (!q) {
      // The last five different pages; everything follows below, sorted by day.
      var seen = {};
      var latest = ALL.filter(function (h) { return !seen[h.url] && (seen[h.url] = true); }).slice(0, 5);
      html = '<div id="latest"><div class="group">Latest viewed</div><div class="list">' +
        latest.map(function (h) { return row(h, clock(h)); }).join("") + "</div></div>";
    }
    list.forEach(function (h) {
      var d = new Date((h.time || 0) * 1000);
      var label = h.time ? dayLabel(d) : "Earlier";
      if (label !== lastDay) {
        if (open) html += "</div>";
        html += '<div class="group">' + esc(label) + '</div><div class="list">';
        lastDay = label; open = true;
      }
      html += row(h, clock(h));
    });
    if (open) html += "</div>";
    out.innerHTML = html;
    Array.prototype.forEach.call(out.querySelectorAll(".item"), function (el) {
      bindOpen(el, el.getAttribute("data-url"));
    });
  }

  filter.addEventListener("input", render);
  confirmClick(document.getElementById("clear"), "Click again to clear", function () {
    send({ type: "clear", target: "history" });
  });
  render();
})();
</script>"#
        .replace("__BASE_JS__", BASE_JS)
        .replace("__ENTRIES__", &script_json(&entries));
    page(ctx, "History", "", &body)
}

// --------------------------------------------------------------------------------------
// Passwords
// --------------------------------------------------------------------------------------

const PASSWORDS_CSS: &str = r#"
  .pw-card { max-width: 620px; margin-bottom: 18px; padding: 18px 20px; background: var(--surface); border: 1px solid var(--line); }
  .pw-card h2 { margin: 0 0 8px; font-size: 1.1em; font-weight: 600; }
  .pw-card p { margin: 0 0 14px; color: var(--muted); line-height: 1.5; }
  .pw-row { display: flex; gap: 8px; margin-bottom: 10px; flex-wrap: wrap; }
  .pw-row input { flex: 1 1 160px; min-width: 0; }
  .pw-row input[type="password"] {
    height: 30px;
    padding: 0 9px;
    background: var(--field);
    border: 1px solid var(--field-border);
    border-radius: 2px;
    outline: none;
    box-shadow: none;
  }
  .pw-row input[type="password"]:focus { border-color: var(--accent); box-shadow: 0 0 0 1px var(--accent); }
  .pw-actions { display: flex; gap: 8px; align-items: center; margin-top: 12px; }
  .pw-actions .spacer { flex: 1; }
  .pw-msg { min-height: 18px; margin-top: 10px; color: var(--danger); font-size: 0.94em; }
  .pw-hint { margin: 12px 0 0; color: var(--faint); font-size: 0.92em; line-height: 1.5; }
  .list.pw-list { margin-bottom: 18px; }
  .item.pw-item .site { flex: 0 0 190px; font-weight: 600; overflow: hidden; text-overflow: ellipsis; }
  .item.pw-item .name { flex: 1 1 0; min-width: 0; overflow: hidden; text-overflow: ellipsis; color: var(--muted); }
  .item.pw-item .pass { flex: 0 0 130px; overflow: hidden; text-overflow: ellipsis; color: var(--muted); font-family: "Cascadia Mono", Consolas, monospace; font-size: 0.92em; }
  .pw-btn {
    flex: 0 0 auto;
    height: 24px;
    padding: 0 9px;
    background: transparent;
    border: 1px solid var(--line);
    border-radius: 2px;
    color: var(--muted);
    font-size: 0.9em;
    cursor: default;
  }
  .pw-btn:hover { color: var(--text); border-color: var(--faint); }
  .pw-btn.danger:hover { color: var(--danger); border-color: var(--danger); }
"#;

/// New, locked or unlocked: the page is drawn from the vault state in `main.rs`, so a reload
/// after each action shows its result.
pub fn passwords_page(ctx: &PageContext<'_>, exists: bool, unlocked: bool, entries: &[(&str, &str, &str)]) -> String {
    let state = json!({
        "exists": exists,
        "unlocked": unlocked,
        "entries": entries
            .iter()
            .map(|(site, username, password)| json!({ "site": site, "username": username, "password": password }))
            .collect::<Vec<_>>(),
    });
    let body = r#"
<div class="page">
  <div class="head">
    <span class="ic">&#xE8D7;</span>
    <h1>Tern Passwords</h1>
    <span class="count" id="count"></span>
  </div>
  <div id="out"></div>
</div>
<script>
(function () {
  "use strict";
  __BASE_JS__
  var S = __STATE__;
  var out = document.getElementById("out");
  var count = document.getElementById("count");
  function say(text) {
    var el = document.getElementById("pw-msg");
    if (el) el.textContent = text;
  }
  function focusFirst() {
    var el = document.getElementById("pw-a");
    if (el) el.focus();
  }

  if (!S.exists) {
    count.textContent = "new";
    out.innerHTML = '<div class="pw-card"><h2>Create your password vault</h2>' +
      '<p>One master password locks every login you save. It is never stored anywhere, so only you know it. ' +
      'If you forget it, the vault can only be reset and <b>all saved passwords are lost</b>.</p>' +
      '<form id="pw-create">' +
      '<div class="pw-row"><input id="pw-a" type="password" placeholder="Master password (at least 8 characters)" autocomplete="new-password" spellcheck="false"></div>' +
      '<div class="pw-row"><input id="pw-b" type="password" placeholder="Repeat the master password" autocomplete="new-password" spellcheck="false"></div>' +
      '<div class="pw-actions"><button class="btn primary" type="submit">Create vault</button></div>' +
      '<div class="pw-msg" id="pw-msg"></div></form></div>';
    document.getElementById("pw-create").addEventListener("submit", function (e) {
      e.preventDefault();
      var a = document.getElementById("pw-a").value, b = document.getElementById("pw-b").value;
      if (a.length < 8) return say("Use at least 8 characters.");
      if (a !== b) return say("The two passwords are not the same.");
      say("");
      send({ type: "password_create", password: a });
    });
    focusFirst();
    return;
  }

  if (!S.unlocked) {
    count.textContent = "locked";
    out.innerHTML = '<div class="pw-card"><h2>The vault is locked</h2>' +
      '<p>Type your master password to use or change your saved logins. Tern never stores it, and it cannot be recovered.</p>' +
      '<form id="pw-unlock">' +
      '<div class="pw-row"><input id="pw-a" type="password" placeholder="Master password" autocomplete="current-password" spellcheck="false"></div>' +
      '<div class="pw-actions"><button class="btn primary" type="submit">Unlock</button>' +
      '<span class="spacer"></span><button class="btn danger" id="pw-forgot" type="button">Forgot password?</button></div>' +
      '<div class="pw-msg" id="pw-msg"></div></form>' +
      '<p class="pw-hint">Forgot password? Resetting deletes the vault and every saved login in it for good. ' +
      'After that you can make a new master password.</p></div>';
    document.getElementById("pw-unlock").addEventListener("submit", function (e) {
      e.preventDefault();
      var a = document.getElementById("pw-a").value;
      if (a) { say(""); send({ type: "password_unlock", password: a }); }
    });
    confirmClick(document.getElementById("pw-forgot"), "Click again: delete every password", function () {
      send({ type: "password_reset" });
    });
    focusFirst();
    return;
  }

  count.textContent = S.entries.length + (S.entries.length === 1 ? " login" : " logins");
  var html = "";
  if (S.entries.length) {
    html += '<div class="list pw-list">';
    S.entries.forEach(function (e, i) {
      html += '<div class="item pw-item">' +
        '<span class="site" title="' + esc(e.site) + '">' + esc(e.site) + '</span>' +
        '<span class="name" title="' + esc(e.username) + '">' + esc(e.username || "no username") + '</span>' +
        '<span class="pass" data-i="' + i + '">\u2022\u2022\u2022\u2022\u2022\u2022\u2022\u2022</span>' +
        '<button class="pw-btn" data-show="' + i + '">Show</button>' +
        '<button class="pw-btn" data-copy="' + i + '">Copy</button>' +
        '<button class="pw-btn danger" data-del="' + i + '" title="Delete this login">Delete</button>' +
        '</div>';
    });
    html += '</div>';
  } else {
    html += '<div class="empty">No saved logins yet. Add one below, or sign in on a website while the vault is unlocked.</div>';
  }
  html += '<div class="pw-card"><h2>Add a login</h2><form id="pw-add">' +
    '<div class="pw-row"><input id="pw-site" type="text" placeholder="Website, for example github.com" spellcheck="false">' +
    '<input id="pw-user" type="text" placeholder="Username or email" spellcheck="false" autocomplete="off"></div>' +
    '<div class="pw-row"><input id="pw-pass" type="password" placeholder="Password" autocomplete="new-password" spellcheck="false"></div>' +
    '<div class="pw-actions"><button class="btn primary" type="submit">Save login</button>' +
    '<span class="spacer"></span><button class="btn" id="pw-lock" type="button">Lock vault</button>' +
    '<button class="btn danger" id="pw-reset" type="button">Delete vault</button></div>' +
    '<div class="pw-msg" id="pw-msg"></div></form>' +
    '<p class="pw-hint">While the vault is unlocked, Tern fills a saved login into the website\'s sign-in form and saves new logins when you sign in.</p></div>';
  out.innerHTML = html;

  Array.prototype.forEach.call(out.querySelectorAll("[data-show]"), function (btn) {
    btn.addEventListener("click", function () {
      var i = Number(btn.getAttribute("data-show"));
      var pass = out.querySelector('.pass[data-i="' + i + '"]');
      var hidden = btn.textContent === "Show";
      pass.textContent = hidden ? S.entries[i].password : "\u2022\u2022\u2022\u2022\u2022\u2022\u2022\u2022";
      btn.textContent = hidden ? "Hide" : "Show";
    });
  });
  Array.prototype.forEach.call(out.querySelectorAll("[data-copy]"), function (btn) {
    btn.addEventListener("click", function () {
      var entry = S.entries[Number(btn.getAttribute("data-copy"))];
      var done = function () {
        btn.textContent = "Copied";
        setTimeout(function () { btn.textContent = "Copy"; }, 1400);
        send({ type: "copied" });
      };
      try { navigator.clipboard.writeText(entry.password).then(done, function () {}); } catch (_) {}
    });
  });
  Array.prototype.forEach.call(out.querySelectorAll("[data-del]"), function (btn) {
    var entry = S.entries[Number(btn.getAttribute("data-del"))];
    confirmClick(btn, "Delete " + entry.site + "?", function () {
      send({ type: "password_delete", index: Number(btn.getAttribute("data-del")) });
    });
  });
  document.getElementById("pw-add").addEventListener("submit", function (e) {
    e.preventDefault();
    var site = document.getElementById("pw-site").value.trim();
    var user = document.getElementById("pw-user").value.trim();
    var pass = document.getElementById("pw-pass").value;
    if (!site) return say("Type the website, for example github.com.");
    if (!pass) return say("Type the password to save.");
    say("");
    send({ type: "password_add", site: site, username: user, password: pass });
  });
  document.getElementById("pw-lock").addEventListener("click", function () { send({ type: "password_lock" }); });
  confirmClick(document.getElementById("pw-reset"), "Click again: delete every password", function () {
    send({ type: "password_reset" });
  });
})();
</script>"#
        .replace("__BASE_JS__", BASE_JS)
        .replace("__STATE__", &script_json(&state));
    page(ctx, "Passwords", PASSWORDS_CSS, &body)
}

// --------------------------------------------------------------------------------------
// Updates
// --------------------------------------------------------------------------------------

const CHANGELOG_MD: &str = include_str!("../CHANGELOG.md");

const UPDATE_CSS: &str = r#"
  .up-card { max-width: 640px; margin-bottom: 18px; padding: 18px 20px; background: var(--surface); border: 1px solid var(--line); }
  .up-card h2 { margin: 0 0 8px; font-size: 1.1em; font-weight: 600; }
  .up-card p { margin: 0 0 12px; color: var(--muted); line-height: 1.5; }
  .up-actions { display: flex; gap: 8px; align-items: center; margin-top: 12px; }
  .up-btn { height: 30px; padding: 0 14px; background: var(--accent); color: var(--accent-text); border: 1px solid var(--accent); border-radius: 2px; cursor: default; }
  .up-btn:hover { filter: brightness(1.08); }
  .up-btn:disabled { opacity: 0.45; filter: none; }
  .up-notes { margin: 10px 0 14px; padding: 10px 12px; max-height: 300px; overflow: auto; background: var(--surface-2); border: 1px solid var(--line); color: var(--text); white-space: pre-wrap; overflow-wrap: anywhere; line-height: 1.5; font: inherit; user-select: text; }
  .up-line { margin: 8px 0; color: var(--muted); }
  .up-bar { height: 4px; margin: 8px 0 4px; background: var(--line); }
  .up-bar div { height: 100%; width: 0; background: var(--accent); transition: width 120ms linear; }
  .up-err { color: var(--danger); }
  .up-cl { max-width: 640px; margin: 0; padding: 14px 16px; background: var(--surface); border: 1px solid var(--line); color: var(--muted); white-space: pre-wrap; overflow-wrap: anywhere; line-height: 1.55; font: inherit; font-size: 0.95em; user-select: text; }
"#;

/// Update page: asks GitHub for the newest release, downloads it and lets Tern restart by itself.
pub fn update_page(ctx: &PageContext<'_>, state: &serde_json::Value) -> String {
    let body = r#"
<div class="page">
  <div class="head">
    <span class="ic">&#xE896;</span>
    <h1>Updates</h1>
    <span class="count" id="up-have"></span>
  </div>
  <div class="up-card">
    <h2>Check for updates</h2>
    <p>Tern updates itself from its releases on GitHub. Nothing about this computer is sent, only the version number is compared.</p>
    <div class="up-actions"><button class="up-btn" id="up-check" type="button">Check for update</button></div>
    <div class="up-line" id="up-status"></div>
  </div>
  <div class="up-card hidden" id="up-release"></div>
  <h2 class="group">Changelog</h2>
  <pre class="up-cl">__CHANGELOG__</pre>
</div>
<script>
(function () {
  "use strict";
  __BASE_JS__
  var S = __STATE__;
  var $ = function (id) { return document.getElementById(id); };

  function render(s) {
    S = s;
    $("up-have").textContent = "You have Tern " + s.version;
    var check = $("up-check");
    check.disabled = s.phase === "checking" || s.phase === "downloading" || s.phase === "ready";
    check.textContent = s.phase === "checking" ? "Checking\u2026" : "Check for update";
    var status = "";
    if (s.phase === "idle") status = "Press the button to look for a newer version.";
    else if (s.phase === "checking") status = "Asking GitHub for the newest version\u2026";
    else if (s.phase === "latest") status = "You have the newest version of Tern.";
    else if (s.phase === "error") status = '<span class="up-err">' + esc(s.detail || "Something went wrong.") + "</span>";
    $("up-status").innerHTML = status;
    var card = $("up-release");
    if (s.release && (s.phase === "available" || s.phase === "downloading" || s.phase === "ready")) {
      var r = s.release;
      var mb = r.size ? " (" + (Math.round(r.size / 1048576 * 10) / 10) + " MB)" : "";
      var html = "<h2>Tern " + esc(r.version) + " is available</h2>";
      html += '<pre class="up-notes">' + esc(r.notes || "No release notes were written for this version.") + "</pre>";
      if (s.phase === "available") {
        html += '<div class="up-actions"><button class="up-btn" id="up-download" type="button">Download update' + mb + "</button></div>";
      } else if (s.phase === "downloading") {
        var pct = s.total ? Math.min(100, Math.round(s.progress * 100 / s.total)) : 0;
        html += '<div class="up-line">Downloading\u2026 ' + pct + "%" + (r.size ? " of " + (Math.round(r.size / 1048576 * 10) / 10) + " MB" : "") +
          '</div><div class="up-bar"><div style="width:' + pct + '%"></div></div>';
      } else {
        html += '<div class="up-line">Update downloaded. Tern closes and starts again with the new version\u2026</div>';
      }
      card.innerHTML = html;
      card.classList.remove("hidden");
      var dl = $("up-download");
      if (dl) dl.addEventListener("click", function () { send({ type: "update_download" }); });
    } else {
      card.classList.add("hidden");
      card.innerHTML = "";
    }
  }

  $("up-check").addEventListener("click", function () { send({ type: "update_check" }); });
  window.ternUpdate = render;
  render(S);
})();
</script>"#
        .replace("__BASE_JS__", BASE_JS)
        .replace("__STATE__", &script_json(state))
        .replace("__CHANGELOG__", &html_escape(CHANGELOG_MD));
    page(ctx, "Update", UPDATE_CSS, &body)
}

// --------------------------------------------------------------------------------------
// Memory
// --------------------------------------------------------------------------------------

const MEMORY_CSS: &str = r#"
  .mem-sum { display: flex; gap: 1px; margin-bottom: 10px; background: var(--line); border: 1px solid var(--line); }
  .mem-sum div { flex: 1; padding: 14px 16px; background: var(--surface); }
  .mem-sum b { display: block; margin-bottom: 4px; font-size: 1.5em; font-weight: 600; font-variant-numeric: tabular-nums; }
  .mem-sum small, .mem-note { color: var(--muted); line-height: 1.5; }
  .mem { width: 100%; border-collapse: collapse; background: var(--surface); border: 1px solid var(--line); }
  .mem th, .mem td { padding: 7px 12px; border-bottom: 1px solid var(--line-soft); text-align: left; vertical-align: top; }
  .mem th { color: var(--muted); font-size: 0.86em; font-weight: 600; }
  .mem .n { text-align: right; white-space: nowrap; font-variant-numeric: tabular-nums; }
  .mem small { display: block; color: var(--faint); overflow-wrap: anywhere; }
"#;

/// Memory of all of Tern's processes. The numbers arrive through `ternMemory`; the page asks for
/// them only while it is visible.
pub fn memory_page(ctx: &PageContext<'_>) -> String {
    let body = r#"
<div class="page">
  <div class="head"><span class="ic">&#xE950;</span><h1>Memory</h1><span class="count" id="count"></span></div>
  <div class="mem-sum">
    <div><b id="s-private"></b>Private working set<br><small>RAM that only Tern uses</small></div>
    <div><b id="s-commit"></b>Commit<br><small>Private memory in RAM or in the page file</small></div>
    <div><b id="s-ws"></b>Working set<br><small>Counts shared memory once per process, so it is too high</small></div>
  </div>
  <p class="mem-note" id="ram"></p>
  <h2 class="group">By component</h2>
  <table class="mem"><thead><tr><th>Component</th><th class="n">Processes</th><th class="n">Private</th><th class="n">Commit</th><th class="n">Working set</th></tr></thead><tbody id="groups"></tbody></table>
  <h2 class="group">Tabs</h2>
  <table class="mem"><thead><tr><th>Tab</th><th>State</th></tr></thead><tbody id="tabs"></tbody></table>
  <h2 class="group">Every process</h2>
  <table class="mem"><thead><tr><th>Process</th><th class="n">PID</th><th class="n">Private</th><th class="n">Commit</th><th class="n">Working set</th></tr></thead><tbody id="procs"></tbody></table>
</div>
<script>
(function () {
  "use strict";
  __BASE_JS__
  var $ = function (id) { return document.getElementById(id); };
  function mb(n) { return n == null ? "n/a" : (n / 1048576).toFixed(n < 104857600 ? 1 : 0) + " MB"; }
  function cells(p) {
    return '<td class="n">' + mb(p.private) + '</td><td class="n">' + mb(p.commit) + '</td><td class="n">' + mb(p.working_set) + "</td>";
  }
  function add(sum, p) {
    sum.count++;
    sum.private = sum.private == null || p.private == null ? null : sum.private + p.private;
    sum.commit += p.commit;
    sum.working_set += p.working_set;
  }
  function empty(role) { return { role: role, count: 0, private: 0, commit: 0, working_set: 0 }; }

  window.ternMemory = function (s) {
    var total = empty(""), groups = {}, procs = "", tabs = "";
    s.processes.forEach(function (p) {
      add(total, p);
      add(groups[p.role] || (groups[p.role] = empty(p.role)), p);
      procs += "<tr><td>" + esc(p.role) + "<small>" + esc(p.detail || p.exe) + '</small></td><td class="n">' + p.pid + "</td>" + cells(p) + "</tr>";
    });
    $("count").textContent = total.count + " processes";
    $("s-private").textContent = mb(total.private);
    $("s-commit").textContent = mb(total.commit);
    $("s-ws").textContent = mb(total.working_set);
    $("ram").textContent = "This PC has " + mb(s.ram_total) + " of RAM, " + mb(s.ram_available) + " are available.";
    $("groups").innerHTML = Object.keys(groups).map(function (k) { return groups[k]; })
      .sort(function (a, b) { return b.commit - a.commit; })
      .map(function (g) { return "<tr><td>" + esc(g.role) + '</td><td class="n">' + g.count + "</td>" + cells(g) + "</tr>"; }).join("");
    s.tabs.forEach(function (t) { tabs += "<tr><td>" + esc(t.title) + "</td><td>" + esc(t.state) + "</td></tr>"; });
    $("tabs").innerHTML = tabs;
    $("procs").innerHTML = procs;
  };
  function ask() { if (!document.hidden) send({ type: "memory_refresh" }); }
  setInterval(ask, 3000);
  document.addEventListener("visibilitychange", ask);
  ask();
})();
</script>"#
        .replace("__BASE_JS__", BASE_JS);
    page(ctx, "Memory", MEMORY_CSS, &body)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Renders every page in both themes to `target/page-dump/` so the HTML/JS can be
    /// inspected or syntax-checked (see AZUREA.md).
    #[test]
    fn render_all_pages() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/page-dump");
        std::fs::create_dir_all(&dir).unwrap();
        let mut history = vec![HistoryEntry {
            url: "https://example.com/a</script>".into(),
            title: "Example \"quoted\" <b>".into(),
            time: 1_766_000_000,
        }];
        // One page twice, so "Latest viewed" has something to skip.
        for page in [1, 1, 2, 3, 4, 5, 6] {
            history.push(HistoryEntry { url: format!("https://example.com/{page}"), title: format!("page {page}"), time: 1_765_900_000 });
        }
        let bookmarks = vec![Bookmark {
            url: "https://www.rust-lang.org/".into(),
            title: "Rust".into(),
        }];
        let settings = Settings::default();
        let shortcuts = vec![Shortcut { name: "A</script>".into(), url: "https://example.com/a</script>".into(), ..Shortcut::default() }];
        assert_eq!(pretty_keys("ctrl+shift+t"), "Ctrl+Shift+T");
        for dark in [true, false] {
            let ctx = PageContext {
                dark,
                icon_url: "data:image/svg+xml;base64,",
                font_family: "",
                ui_scale: 1.0,
                compact: false,
                silent: false,
                theme_vars: "",
                theme_css: "",
            };
            let quiet = PageContext { silent: true, dark, icon_url: ctx.icon_url, font_family: "", ui_scale: 1.0, compact: false, theme_vars: "", theme_css: "" };
            let tag = if dark { "dark" } else { "light" };
            let pages = [
                ("start", start_page(&ctx, "duckduckgo", &bookmarks, &shortcuts)),
                ("start-empty", start_page(&ctx, "google", &[], &[])),
                ("downloads", downloads_page(&ctx)),
                ("shortcuts", shortcuts_page(&ctx)),
                ("privacy", privacy_page(&ctx)),
                ("tutorial", tutorial_page(&ctx, &settings)),
                ("silent-tutorial", tutorial_page(&quiet, &settings)),
                ("silent-settings", silent_settings_page(&quiet)),
                ("settings", settings_page(&ctx, &settings, "C:\\tern")),
                ("history", history_page(&ctx, &history)),
                ("bookmarks", bookmarks_page(&ctx, &bookmarks)),
                ("passwords-new", passwords_page(&ctx, false, false, &[])),
                ("passwords-locked", passwords_page(&ctx, true, false, &[])),
                ("passwords-open", passwords_page(&ctx, true, true, &[("github.com", "octocat", "s3cret")])),
                ("memory", memory_page(&ctx)),
                (
                    "update-idle",
                    update_page(
                        &ctx,
                        &json!({ "version": "0.3.0", "phase": "idle", "detail": "", "progress": 0, "total": 0, "release": null }),
                    ),
                ),
                (
                    "update-available",
                    update_page(
                        &ctx,
                        &json!({
                            "version": "0.3.0", "phase": "available", "detail": "", "progress": 0, "total": 1_600_000,
                            "release": { "version": "0.4.0", "notes": "Faster tabs & fixes", "size": 1_600_000 }
                        }),
                    ),
                ),
                (
                    "silent",
                    silent_page(&quiet, "brave", &[("System", "Linux".into())], &json!({ "phase": "connect", "progress": 5, "detail": "x" }), &["example.com"]),
                ),
            ];
            for (name, html) in pages {
                assert!(!html.contains("__"), "unfilled placeholder in {name}");
                assert!(!html.contains("a</script>"), "unescaped data in {name}");
                std::fs::write(dir.join(format!("{name}-{tag}.html")), html).unwrap();
            }
        }
    }
}

// --------------------------------------------------------------------------------------
// Bookmarks
// --------------------------------------------------------------------------------------

pub fn bookmarks_page(ctx: &PageContext<'_>, bookmarks: &[Bookmark]) -> String {
    let entries: Vec<_> = bookmarks
        .iter()
        .map(|b| json!({ "url": b.url, "title": b.title }))
        .collect();
    let body = r#"
<div class="page">
  <div class="head">
    <span class="ic">&#xE734;</span>
    <h1>Bookmarks</h1>
    <span class="count" id="count"></span>
    <span class="grow"></span>
    <div class="filter"><span class="ic">&#xE721;</span><input id="filter" type="search" placeholder="Search bookmarks" spellcheck="false"></div>
  </div>
  <div id="out"></div>
</div>
<script>
(function () {
  "use strict";
  __BASE_JS__
  var ALL = __ENTRIES__;
  var out = document.getElementById("out");
  var filter = document.getElementById("filter");

  function render() {
    document.getElementById("count").textContent = ALL.length + (ALL.length === 1 ? " bookmark" : " bookmarks");
    var q = filter.value.trim().toLowerCase();
    var list = ALL.filter(function (b) {
      return !q || (b.url + " " + b.title).toLowerCase().indexOf(q) !== -1;
    });
    if (!list.length) {
      out.innerHTML = '<div class="empty"><span class="ic">&#xE734;</span>' +
        (q ? "Nothing matches \u201c" + esc(q) + "\u201d." : "No bookmarks yet. Press <kbd>Ctrl+D</kbd> on a page to add one.") + '</div>';
      return;
    }
    var html = '<div class="list">';
    list.forEach(function (b) {
      html += '<div class="item" data-url="' + esc(b.url) + '" title="' + esc(b.url) + '">' +
        '<span class="fav">' + favHtml(b.url) + '</span>' +
        '<span class="title">' + esc(b.title || b.url) + '</span><span class="host">' + esc(b.url) + '</span>' +
        '<button class="x ic" title="Remove bookmark">&#xE711;</button></div>';
    });
    out.innerHTML = html + '</div>';
    Array.prototype.forEach.call(out.querySelectorAll(".item"), function (el) {
      var url = el.getAttribute("data-url");
      bindOpen(el, url);
      el.querySelector(".x").addEventListener("click", function () {
        send({ type: "toggle_bookmark_url", url: url });
        ALL = ALL.filter(function (b) { return b.url !== url; });
        render();
      });
    });
  }

  filter.addEventListener("input", render);
  render();
})();
</script>"#
        .replace("__BASE_JS__", BASE_JS)
        .replace("__ENTRIES__", &script_json(&entries));
    page(ctx, "Bookmarks", "", &body)
}
