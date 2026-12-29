#![windows_subsystem = "windows"]

mod assistant;
mod config;
mod downloads;
mod exceptions;
mod features;
mod icon;
mod memory;
mod native_menu;
mod pages;
mod passwords;
mod permissions;
mod persona;
mod privacy;
mod profiles;
mod router;
mod shortcuts;
mod themes;
mod tools;
mod tor;
mod trail;
mod update;
mod util;
mod view_events;
mod window_frame;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{BufRead, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::platform::windows::WindowAttributesExtWindows;
use winit::window::{Fullscreen, Icon, Theme as WinitTheme, Window, WindowId};
use wry::dpi::{LogicalPosition, LogicalSize as WryLogicalSize};
use wry::{
    MemoryUsageLevel, NewWindowResponse, PageLoadEvent, PermissionResponse, Rect, WebContext, WebView, WebViewBuilder,
    WebViewBuilderExtWindows, WebViewExtWindows,
};

use crate::config::{
    Bookmark, HistoryEntry, SessionFile, SessionTab, Settings,
};
use crate::assistant::Action;
use crate::pages::PageContext;
use crate::persona::Persona;
use crate::tor::TorStatus;
use crate::trail::Trail;
use crate::util::{
    base64_encode, copy_to_clipboard, from_webview_url, is_internal_url, is_web_url, json_string,
    resolve_url, to_webview_url, BOOKMARKS_URL, BRAND, HISTORY_URL, INTERNAL_URLS, MEMORY_URL, PAGE_SCHEME,
    DOWNLOADS_URL, PASSWORDS_URL, PRIVACY_URL, SETTINGS_URL, SHORTCUTS_URL, SILENT_URLS, START_URL, TUTORIAL_URL, UPDATE_URL,
};
use crate::config::SilentSettings;
use crate::exceptions::Exception;
use crate::features::{More, Relaunch};
use crate::router::Router;
use crate::view_events::{Keymap, ViewEvent};

const CHROME_HTML: &str = include_str!("../ui/chrome.html");

const TAB_H: f64 = 34.0;
const NAV_H: f64 = 40.0;
const FIND_H: f64 = 36.0;
const STATUS_H: f64 = 22.0;
const COMPACT_TAB_H: f64 = 30.0;
const COMPACT_NAV_H: f64 = 34.0;
const COMPACT_FIND_H: f64 = 32.0;
const COMPACT_STATUS_H: f64 = 20.0;
/// Width of the Tern Assistant panel.
const ASSISTANT_W: f64 = 340.0;
/// How long a page takes to slide from one tab to the next.
const SLIDE_TIME: f64 = 0.26;

/// A running page slide between two tabs. Only one page moves; the other stays put, so there
/// is never a gap and no window region is needed (the moved page leaves the window on its own).
#[derive(Clone, Copy)]
struct Slide {
    old_id: u64,
    new_id: u64,
    start: Instant,
    /// +1: the pages move left (a tab on the left was picked, or a new tab), -1: right.
    dir: f64,
    /// Over-slide: the new page glides over the old one. Otherwise the old page slides away
    /// to reveal the new one underneath (when a page coming from the right would cross the
    /// open assistant panel).
    over: bool,
}

/// Changes are written to disk at most this often.
const SAVE_DELAY: Duration = Duration::from_secs(2);

/// Must be the same for all views. There is no switch against slowing down background pages: the
/// engine only cleans up the memory of pages it may treat as background. Pinned tabs and tabs
/// with sound keep a visible controller instead (`tend_tabs`), so they always run at full speed.
const BROWSER_ARGS: &str = "--autoplay-policy=no-user-gesture-required";

/// How long to wait before asking a background tab again that did not answer or refused to sleep.
const TAB_RETRY: Duration = Duration::from_secs(60);

const CONTENT_INIT_SCRIPT: &str = r##"
(function () {
  "use strict";
  var KEYMAP = __KEYMAP__;
  var BLOCK = __BLOCK__;
  function send(msg) {
    try { window.ipc.postMessage(JSON.stringify(msg)); } catch (_) {}
  }

  // Shortcuts with Ctrl/Alt and function keys are handled natively (view_events.rs). This part
  // covers single keys and any other combination from the settings.
  var actionByCombo = {};
  function rebuildKeymap(map) {
    actionByCombo = {};
    if (!map) return;
    for (var action in map) {
      if (Object.prototype.hasOwnProperty.call(map, action)) {
        var combo = String(map[action] || "").trim().toLowerCase();
        if (combo) actionByCombo[combo] = action;
      }
    }
  }
  rebuildKeymap(KEYMAP);
  window.__ternSetKeymap = rebuildKeymap;

  // Best-effort tracker blocking.
  var TRACKERS = __TRACKERS__;
  window.__ternBlocking = !!BLOCK;
  window.__ternSetBlocking = function (on) { window.__ternBlocking = !!on; };
  function isBlocked(url) {
    try {
      if (!window.__ternBlocking) return false;
      var host = new URL(String(url || ""), location.href).hostname;
      for (var i = 0; i < TRACKERS.length; i++) {
        if (host === TRACKERS[i] || host.endsWith("." + TRACKERS[i])) {
          // Counted on tern://privacy.
          send({ type: "blocked", host: TRACKERS[i] });
          return true;
        }
      }
    } catch (_) {}
    return false;
  }
  try {
    var realFetch = window.fetch;
    if (realFetch) {
      window.fetch = function (input, init) {
        var url = "";
        try { url = typeof input === "string" ? input : (input && input.url) || ""; } catch (_) {}
        if (isBlocked(url)) return Promise.reject(new TypeError("Blocked by Tern"));
        return realFetch.apply(this, arguments);
      };
    }
    var openXhr = XMLHttpRequest.prototype.open;
    var sendXhr = XMLHttpRequest.prototype.send;
    XMLHttpRequest.prototype.open = function (method, url) {
      this.__ternBlocked = isBlocked(url);
      return openXhr.apply(this, arguments);
    };
    XMLHttpRequest.prototype.send = function () {
      if (this.__ternBlocked) {
        // Fail like a network error, so the page can carry on.
        var xhr = this;
        setTimeout(function () {
          xhr.dispatchEvent(new Event("error"));
          xhr.dispatchEvent(new Event("loadend"));
        }, 0);
        return;
      }
      return sendXhr.apply(this, arguments);
    };
    if (navigator.sendBeacon) {
      var realBeacon = navigator.sendBeacon.bind(navigator);
      navigator.sendBeacon = function (url, data) {
        if (isBlocked(url)) return false;
        return realBeacon(url, data);
      };
    }
  } catch (_) {}

  // Before a background tab is unloaded, Tern asks whether something in it would be lost.
  // Fields the user really edited are remembered with the text they had before. When in doubt
  // the answer is yes; the tab then only sleeps.
  var edited = [], oldTexts = new WeakMap(), clickedFrame = null;
  function fieldText(el) {
    return typeof el.value === "string" ? el.value : String(el.textContent || "");
  }
  function editedField(e) {
    var el = (e.composedPath && e.composedPath()[0]) || e.target;
    if (el && el.nodeType === 3) el = el.parentElement;
    if (!el || el.nodeType !== 1) return null;
    if (el.isContentEditable) {
      while (el.parentElement && el.parentElement.isContentEditable) el = el.parentElement;
    }
    return el;
  }
  function beforeEdit(e) {
    var el = editedField(e);
    if (el && !oldTexts.has(el) && (el.isContentEditable || /^(INPUT|TEXTAREA)$/.test(el.tagName))) {
      var text = fieldText(el);
      // A long text is not copied; any edit in it counts.
      oldTexts.set(el, text.length < 20000 ? text : null);
    }
  }
  function noteEdit(e) {
    if (!e.isTrusted) return;
    var el = editedField(e);
    if (!el || edited.some(function (ref) { return ref.deref() === el; })) return;
    edited = edited.filter(function (ref) { var old = ref.deref(); return old && old.isConnected; });
    edited.push(new WeakRef(el));
  }
  function isUnsaved(el) {
    if (!el || !el.isConnected) return false;
    var tag = el.tagName, type = String(el.type || "").toLowerCase();
    if (tag === "CANVAS") return true;
    if (tag === "SELECT" || type === "checkbox" || type === "radio" || type === "range" || type === "color") return !!el.form;
    if (type === "file") return !!(el.files && el.files.length);
    if (tag !== "INPUT" && tag !== "TEXTAREA" && !el.isContentEditable) return false;
    if (type === "search" || /^(q|s|query|search|search_query)$/i.test(el.name || "") || el.closest("[role=search]")) return false;
    // Some editors only use a tiny hidden field to receive the keys and empty it all the time.
    var box = el.getBoundingClientRect();
    if (tag !== "INPUT" && (box.width < 30 || box.height < 8)) return true;
    return fieldText(el) !== (oldTexts.has(el) ? oldTexts.get(el) : "");
  }
  document.addEventListener("focusin", beforeEdit, true);
  document.addEventListener("beforeinput", function (e) { beforeEdit(e); noteEdit(e); }, true);
  ["input", "change", "paste", "drop"].forEach(function (name) { document.addEventListener(name, noteEdit, true); });
  document.addEventListener("pointerdown", function (e) {
    if (e.target && e.target.tagName === "CANVAS") noteEdit(e);
  }, true);
  // What happens inside a frame is not visible here, so a frame the user clicked into counts.
  window.addEventListener("blur", function () {
    setTimeout(function () {
      var el = document.activeElement;
      var clicked = navigator.userActivation && navigator.userActivation.hasBeenActive;
      if (el && clicked && /^(IFRAME|FRAME|EMBED|OBJECT)$/.test(el.tagName)) clickedFrame = new WeakRef(el);
    }, 0);
  });
  window.__ternKeep = function () {
    var frame = clickedFrame && clickedFrame.deref();
    var keep = typeof window.onbeforeunload === "function" || !!(frame && frame.isConnected) ||
      edited.some(function (ref) { return isUnsaved(ref.deref()); });
    return { keep: keep, x: window.scrollX, y: window.scrollY };
  };
  // Scrolls a page that was unloaded back to its place. Long pages grow while they load.
  window.__ternScrollBack = function (x, y) {
    var tries = 0, stop = false;
    ["wheel", "keydown", "pointerdown"].forEach(function (name) {
      window.addEventListener(name, function () { stop = true; }, { capture: true, once: true, passive: true });
    });
    (function go() {
      if (stop) return;
      window.scrollTo({ left: x, top: y, behavior: "instant" });
      if (Math.abs(window.scrollY - y) > 2 && ++tries < 15) setTimeout(go, 200);
    })();
  };

  // Find-in-page helpers.
  window.__ternFindCount = function (q) {
    if (!q) return 0;
    var needle = String(q).toLowerCase();
    var count = 0;
    try {
      var root = document.body || document.documentElement;
      if (!root) return 0;
      var walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
        acceptNode: function (node) {
          var p = node.parentNode;
          if (!p) return NodeFilter.FILTER_REJECT;
          var tag = (p.nodeName || "").toUpperCase();
          if (tag === "SCRIPT" || tag === "STYLE" || tag === "NOSCRIPT" || tag === "TEXTAREA") {
            return NodeFilter.FILTER_REJECT;
          }
          if (!node.nodeValue || !node.nodeValue.trim()) return NodeFilter.FILTER_REJECT;
          return NodeFilter.FILTER_ACCEPT;
        }
      });
      var node;
      var guard = 0;
      while ((node = walker.nextNode()) && guard < 100000) {
        guard++;
        var text = node.nodeValue.toLowerCase();
        var idx = text.indexOf(needle);
        while (idx !== -1) {
          count++;
          idx = text.indexOf(needle, idx + needle.length);
        }
      }
    } catch (_) {}
    return count;
  };
  window.__ternFindStep = function (q, backwards) {
    if (!q) return false;
    try { return window.find(String(q), false, !!backwards, true); } catch (_) { return false; }
  };

  // Tern Passwords: fills a login form, and reports logins so they can be saved.
  window.__ternFillLogin = function (username, password) {
    try {
      var tries = 0;
      function setVal(el, value) {
        try {
          var desc = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value");
          desc.set.call(el, value);
        } catch (_) { el.value = value; }
        el.dispatchEvent(new Event("input", { bubbles: true }));
        el.dispatchEvent(new Event("change", { bubbles: true }));
      }
      function attempt() {
        var pass = null, user = null;
        var inputs = document.querySelectorAll("input");
        for (var i = 0; i < inputs.length; i++) {
          var el = inputs[i], type = (el.type || "text").toLowerCase();
          if (type === "password" && !el.disabled && !el.readOnly && el.getClientRects().length) { pass = el; break; }
        }
        if (!pass) {
          if (++tries < 20) setTimeout(attempt, 300);
          return;
        }
        var list = (pass.form || document).querySelectorAll("input");
        for (var j = 0; j < list.length; j++) {
          var t = list[j], ty = (t.type || "text").toLowerCase();
          if (t === pass) break;
          if ((ty === "text" || ty === "email" || ty === "tel") && !t.disabled && t.getClientRects().length) user = t;
        }
        if (user && username && !user.value) setVal(user, username);
        if (password && !pass.value) setVal(pass, password);
      }
      attempt();
    } catch (_) {}
  };
  document.addEventListener("submit", function (event) {
    try {
      var form = event.target;
      if (!form || !form.querySelectorAll) return;
      var inputs = form.querySelectorAll("input");
      var pass = null, user = null;
      for (var i = 0; i < inputs.length; i++) {
        var el = inputs[i], type = (el.type || "text").toLowerCase();
        if (el.disabled || !el.value) continue;
        if (type === "password") pass = el;
        else if ((type === "text" || type === "email" || type === "tel") && !pass) user = el;
      }
      if (pass && pass.value) {
        send({ type: "login_submit", site: location.hostname, username: user ? user.value : "", password: pass.value });
      }
    } catch (_) {}
  }, true);
  document.addEventListener("copy", function () {
    try {
      var sel = window.getSelection();
      var a = document.activeElement;
      var field = a && (a.tagName === "TEXTAREA" || (a.tagName === "INPUT" && /^(text|search|url|email|tel|password)$/i.test(a.type)));
      var inField = field && typeof a.selectionStart === "number" && a.selectionStart !== a.selectionEnd;
      if (inField || (sel && !sel.isCollapsed)) send({ type: "copied" });
    } catch (_) {}
  }, true);
  window.addEventListener("contextmenu", function (event) {
    event.preventDefault();
    send({ type: "page_menu" });
  }, true);

  // The drag veil: the page fades to the theme colour with the Tern icon while the window is
  // dragged (together with the chrome).
  var ternVeil = null, ternVeilTimer = 0;
  window.__ternVeil = function (on, icon, bg) {
    try {
      if (!ternVeil) {
        ternVeil = document.createElement("div");
        var s = ternVeil.style;
        s.position = "fixed"; s.left = "0"; s.top = "0"; s.width = "100%"; s.height = "100%";
        s.zIndex = "2147483647"; s.display = "none"; s.alignItems = "center"; s.justifyContent = "center";
        s.opacity = "0"; s.pointerEvents = "none"; s.backgroundColor = "#242424";
        var pic = document.createElement("img");
        pic.alt = ""; pic.draggable = false;
        pic.style.width = "116px"; pic.style.height = "116px"; pic.style.opacity = "0.95";
        pic.style.transform = "scale(0.92)"; pic.style.transition = "transform 220ms ease";
        ternVeil.appendChild(pic);
        (document.documentElement || document).appendChild(ternVeil);
      }
      var dark = true;
      try { dark = window.matchMedia("(prefers-color-scheme: dark)").matches; } catch (_) {}
      // The colour comes from Tern itself so the page veil matches the window's.
      var veilBg = bg || (dark ? "#242424" : "#e6e6e6");
      ternVeil.style.backgroundColor = veilBg;
      // While the veil is up a scrollbar turns invisible and its strip takes the veil colour.
      // Nothing is hidden or resized, so the page (and the centred icon) does not move a pixel.
      var veilRoot = document.documentElement;
      if (veilRoot) {
        if (!document.getElementById("tern-veil-style")) {
          var veilStyle = document.createElement("style");
          veilStyle.id = "tern-veil-style";
          veilStyle.textContent = "html.tern-veilbars{scrollbar-color:transparent transparent !important;" +
            "background-color:var(--tern-veil-bg,#242424) !important;scrollbar-gutter:stable}";
          (document.head || veilRoot).appendChild(veilStyle);
        }
        veilRoot.style.setProperty("--tern-veil-bg", veilBg);
        veilRoot.classList.toggle("tern-veilbars", !!on);
      }
      var img = ternVeil.firstChild;
      if (icon && img.getAttribute("src") !== icon) img.setAttribute("src", icon);
      clearTimeout(ternVeilTimer);
      if (on) {
        // Shown at once, no fade-in: the page veil and the chrome veil fade in over different
        // colours, which flashed a slightly different shade at the edges for a moment.
        ternVeil.style.transition = "none";
        ternVeil.style.display = "flex";
        ternVeil.style.opacity = "1";
        img.style.transform = "scale(1)";
      } else {
        ternVeil.style.transition = "opacity 220ms ease";
        ternVeil.style.opacity = "0";
        ternVeilTimer = setTimeout(function () {
          if (ternVeil && ternVeil.style.opacity === "0") ternVeil.style.display = "none";
        }, 280);
      }
    } catch (_) {}
  };

  // Scrollbars stay hidden (the mouse wheel scrolls); Settings can bring them back. The
  // gutter stays reserved, so turning them on or off does not move the page.
  window.__ternShowBars = __SHOWBARS__;
  window.__ternBars = function (show) {
    try {
      window.__ternShowBars = !!show;
      var barsRoot = document.documentElement;
      if (!barsRoot) return;
      if (!document.getElementById("tern-bars-style")) {
        var barsStyle = document.createElement("style");
        barsStyle.id = "tern-bars-style";
        barsStyle.textContent = "html.tern-hidebars{scrollbar-width:none !important;scrollbar-gutter:stable}" +
          "html.tern-hidebars::-webkit-scrollbar{display:none !important}";
        (document.head || barsRoot).appendChild(barsStyle);
      }
      barsRoot.classList.toggle("tern-hidebars", !window.__ternShowBars);
    } catch (_) {}
  };
  window.__ternBars(window.__ternShowBars);
  if (!document.documentElement) {
    document.addEventListener("DOMContentLoaded", function () { window.__ternBars(window.__ternShowBars); });
  }

  // CAPTCHA helper (Settings -> Auto-tick CAPTCHA boxes): in the frames of Cloudflare Turnstile,
  // Google reCAPTCHA and hCaptcha, click the "I am human" box when it appears. It cannot solve
  // picture puzzles; it only ticks the box.
  window.__ternCaptcha = __CAPTCHA__;
  (function () {
    var host = "", path = "";
    try { host = String(location.hostname || ""); path = String(location.pathname || ""); } catch (_) { return; }
    var kind = "";
    if (host === "challenges.cloudflare.com") kind = "turnstile";
    else if ((host === "www.google.com" || host === "www.recaptcha.net" || host === "recaptcha.net") && path.indexOf("recaptcha") >= 0) kind = "recaptcha";
    else if (host.indexOf("hcaptcha.com") >= 0) kind = "hcaptcha";
    if (!kind) return;
    var tries = 0;
    function deepFind(selector, root) {
      var found = root.querySelector ? root.querySelector(selector) : null;
      if (found) return found;
      var all = root.querySelectorAll ? root.querySelectorAll("*") : [];
      for (var i = 0; i < all.length; i++) {
        if (all[i].shadowRoot) { found = deepFind(selector, all[i].shadowRoot); if (found) return found; }
      }
      return null;
    }
    function tick() {
      if (window.__ternCaptcha === false || tries >= 6) return;
      try {
        var box = null;
        if (kind === "recaptcha") box = deepFind("#recaptcha-anchor", document);
        else box = deepFind('input[type="checkbox"]', document) || deepFind('[role="checkbox"]', document);
        if (!box) return;
        if (box.checked || (box.getAttribute && box.getAttribute("aria-checked") === "true")) return;
        tries++;
        if (box.click) box.click();
        else if (box.parentElement) box.parentElement.click();
      } catch (_) {}
    }
    setTimeout(tick, 500);
    var captchaTimer = setInterval(tick, 900);
    setTimeout(function () { clearInterval(captchaTimer); }, 60000);
  })();

  // While pages slide, scrollbars are hidden; the gutter stays reserved so nothing reflows.
  window.__ternSlide = function (on) {
    try {
      var root = document.documentElement;
      if (!root) return;
      if (on) {
        if (!document.getElementById("tern-sliding-style")) {
          var style = document.createElement("style");
          style.id = "tern-sliding-style";
          style.textContent = "html.tern-sliding{scrollbar-width:none !important;scrollbar-gutter:stable}" +
            "html.tern-sliding::-webkit-scrollbar{display:none !important}";
          (document.head || root).appendChild(style);
        }
        root.classList.add("tern-sliding");
      } else {
        root.classList.remove("tern-sliding");
      }
    } catch (_) {}
  };

  // Keyboard handling.
  function comboOf(e) {
    var key = (e.key || "").toLowerCase().replace(/^arrow/, "");
    var ctrl = e.ctrlKey || e.metaKey;
    var plusMinus = false;
    if (ctrl && (key === "+" || key === "=")) { key = "plus"; plusMinus = true; }
    else if (ctrl && (key === "-" || key === "_")) { key = "minus"; plusMinus = true; }
    var parts = [];
    if (ctrl) parts.push("ctrl");
    if (e.altKey) parts.push("alt");
    if (e.shiftKey && !plusMinus) parts.push("shift");
    parts.push(key);
    return parts.join("+");
  }
  function isTyping(e) {
    // composedPath sees text fields inside web components too
    var t = (e.composedPath && e.composedPath()[0]) || e.target || {};
    var tag = (t.tagName || "").toUpperCase();
    return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || !!t.isContentEditable;
  }
  var lastY = 0;
  window.addEventListener("keydown", function (event) {
    if (event.defaultPrevented || event.isComposing || event.getModifierState("AltGraph")) return;
    var typing = isTyping(event);
    var ctrl = event.ctrlKey || event.metaKey;
    var alt = event.altKey;
    var key = (event.key || "").toLowerCase();
    if (typing && !ctrl && !alt) return;
    var combo = comboOf(event);
    var action = actionByCombo[combo];
    if (!action && !typing && !ctrl && !alt && !event.shiftKey) {
      if (key === "h") action = "back";
      else if (key === "l") action = "forward";
      else if (key === "y") {
        var now = Date.now();
        if (now - lastY < 900) { lastY = 0; action = "copy_url"; }
        else { lastY = now; return; }
      }
    }
    if (action) {
      event.preventDefault();
      event.stopPropagation();
      send({ type: "action", action: action });
    }
  }, true);
})();
"##;

/// Headless / MCP: the page as JSON — address, title and visible text (a bigger slice than the
/// assistant's page text, since an agent asked for the whole page).
const HEADLESS_TEXT_JS: &str = r##"(function () {
  try {
    var text = document.body ? document.body.innerText : "";
    if (!text && document.documentElement) text = document.documentElement.innerText || "";
    text = String(text || "").replace(/[ \t]+/g, " ").replace(/\n{3,}/g, "\n\n").trim().slice(0, 24000);
    return JSON.stringify({ url: location.href || "", title: document.title || "", text: text });
  } catch (_) { return ""; }
})()"##;

/// Turns the scrollbars of a sliding page off and back on (see `__ternSlide` in the content script).
const SLIDE_BARS_HIDE: &str = "window.__ternSlide && window.__ternSlide(true);";
const SLIDE_BARS_SHOW: &str = "window.__ternSlide && window.__ternSlide(false);";

/// Asks a page whether something in it would be lost, and where it is scrolled to. Pages without
/// Tern's script (a blank page) have nothing to lose.
const TAB_CHECK_JS: &str = "window.__ternKeep ? window.__ternKeep() : ({ keep: false, x: 0, y: 0 })";

/// Reads the visible text of the page for the assistant (only when the user allowed it): plain
/// text with the title and address, cut to what the local model can take. Nothing is kept.
const PAGE_TEXT_JS: &str = r##"(function () {
  try {
    var text = document.body ? document.body.innerText : "";
    if (!text && document.documentElement) text = document.documentElement.innerText || "";
    text = String(text || "").replace(/\s+/g, " ").trim().slice(0, 2600);
    return JSON.stringify({ title: document.title || "", url: location.href || "", text: text });
  } catch (_) { return ""; }
})()"##;

#[derive(Debug)]
enum UserEvent {
    /// `trusted` is true for the window chrome and tern:// pages, false for websites.
    Ipc { tab: Option<u64>, trusted: bool, body: String },
    Title { tab: u64, title: String },
    View { tab: u64, event: ViewEvent },
    /// The window became active again without a click.
    Activated,
    Load { tab: u64, started: bool },
    /// The engine remembered permissions that Tern did not know.
    PermissionsChanged,
    /// Silent Tern: the website exceptions were edited.
    Exceptions(Vec<Exception>),
    /// Silent Tern: whether the loaded page is a security check.
    CheckPage { tab: u64, found: bool },
    PageInfo(String),
    /// Data for the built-in page in this tab.
    PageData { tab: u64, data: Value },
    SiteCleared { tab: Option<u64>, site: String },
    ProfileDeleted { tab: u64, result: Result<(), String> },
    FindResult { tab: u64, result: String },
    /// Answer of a background tab to `TAB_CHECK_JS`.
    TabCheck { tab: u64, answer: String },
    /// The engine agreed (or not) to freeze a background tab.
    TabSlept { tab: u64, agreed: bool },
    /// Back/Forward list of a tab. `step`: go back (true) or forward (false); None: unload it.
    TabHistory { tab: u64, step: Option<bool>, answer: String },
    /// The engine's processes, for the tern://memory page in this tab.
    Memory { tab: u64, engine: Vec<memory::EngineProcess> },
    /// Silent Tern: the main window asks for another website. `quiet` keeps it in the background.
    OpenUrl { url: String, quiet: bool },
    Tor(TorStatus),
    Assistant(assistant::Event),
    /// The page text for a question was read from the active tab.
    AssistantPage { question: String, result: String },
    /// The updater asked GitHub what the newest version is.
    UpdateChecked(Result<Option<update::Release>, String>),
    UpdateProgress(u64, u64),
    UpdateDownloaded(Result<PathBuf, String>),
    /// `--headless` / `--mcp`: the loaded page's text, as JSON.
    HeadlessPage(String),
    /// `--mcp`: one JSON-RPC line from stdin, and the end of stdin.
    McpLine(String),
    McpEnd,
    /// Login cookies are kept, Tern can end now.
    Quit,
}

/// `--headless <url>` / `--mcp`: a hidden window loads one page and hands back its text, then
/// ends (`--headless`) or answers the pending JSON-RPC call (`--mcp`). It runs in its own
/// throwaway profile, never the user's.
struct Headless {
    /// CLI: print JSON instead of readable text.
    json: bool,
    /// MCP: the id of the call this page load answers (None = a CLI run).
    mcp_id: Option<Value>,
    url: String,
    tab: Option<u64>,
    started: Instant,
    /// The text was already asked for when the load finished.
    asked: bool,
    /// Re-reads so far, when a finished event turned out to belong to a blank/early document.
    tries: u8,
}

/// State of the tern://update page. Nothing is kept on disk except the downloaded update.
struct UpdatePanel {
    /// "idle" | "checking" | "latest" | "available" | "downloading" | "ready" | "error"
    phase: &'static str,
    detail: String,
    release: Option<update::Release>,
    progress: u64,
    total: u64,
}

/// Everything that makes this window a Silent Tern.
struct Silent {
    persona: Rc<Persona>,
    tor: TorStatus,
    /// Decides for every connection: Tor, or the normal one for a website exception.
    router: Option<Router>,
}

/// State of the Tern Assistant panel. The chat only lives in memory.
struct AssistantPanel {
    open: bool,
    worker: Option<assistant::Worker>,
    phase: &'static str,
    detail: String,
    progress: u32,
    reasons: Vec<String>,
    messages: Vec<Value>,
    /// Address the last answer opened, only for the reply below it.
    dirty: Cell<bool>,
}

#[derive(Clone)]
struct ClosedTab {
    url: String,
    title: String,
    pinned: bool,
    index: usize,
}

/// Rendered tern:// pages, read by the protocol handler of every tab.
type PageStore = Arc<Mutex<HashMap<&'static str, String>>>;

struct Tab {
    id: u64,
    url: String,
    /// Section of a built-in page to open at, for example "downloads" in the settings.
    place: String,
    title: String,
    view: Option<WebView>,
    pinned: bool,
    audible: bool,
    muted: bool,
    zoom: f64,
    loading: bool,
    suspended: bool,
    /// The controller is switched off and the page is, or soon will be, frozen.
    asleep: bool,
    /// The engine confirmed that the page is frozen.
    frozen: bool,
    /// Something in the page would be lost, so it may sleep but not be unloaded.
    keep: bool,
    /// Earliest time for the next step in `tend_tabs`.
    retry_at: Option<Instant>,
    /// Where the page was scrolled to, and its address, for when it loads again.
    scroll: Option<(String, f64, f64)>,
    /// Back/Forward pages from before the tab was unloaded.
    trail: Trail,
    last_active: Instant,
    favicon: String,
    can_back: bool,
    can_forward: bool,
    /// Hash of the tern:// page this tab shows, to notice outdated ones.
    page_hash: u64,
    /// False until the time zone is in place (Silent Tern only).
    prepared: bool,
    /// Website that waits for the Tor connection.
    waiting: bool,
}

impl Tab {
    fn new(id: u64, url: String, title: String, pinned: bool) -> Self {
        let (url, place) = split_place(&url);
        Self {
            id,
            url,
            place,
            title,
            view: None,
            pinned,
            audible: false,
            muted: false,
            zoom: 1.0,
            loading: false,
            suspended: false,
            asleep: false,
            frozen: false,
            keep: false,
            retry_at: None,
            scroll: None,
            trail: Trail::default(),
            last_active: Instant::now(),
            favicon: String::new(),
            can_back: false,
            can_forward: false,
            page_hash: 0,
            prepared: true,
            waiting: false,
        }
    }

    /// What the engine has to load.
    fn address(&self) -> String {
        if self.place.is_empty() {
            to_webview_url(&self.url)
        } else {
            to_webview_url(&format!("{}#{}", self.url, self.place))
        }
    }

    fn has_back(&self) -> bool {
        self.can_back || !self.trail.back.is_empty()
    }

    fn has_forward(&self) -> bool {
        self.can_forward || !self.trail.forward.is_empty()
    }
}

/// What a background tab is due for.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Rest {
    /// Ask the page for unsaved input, then let it sleep.
    Check,
    /// The engine refused to freeze it; try again.
    Sleep,
    Unload,
}

#[derive(Clone, Copy)]
struct Metrics {
    tab_h: f64,
    nav_h: f64,
    find_h: f64,
    status_h: f64,
}

impl Metrics {
    /// `bars`: how many bars (find, question) are open above the page.
    fn top_h(&self, bars: f64) -> f64 {
        self.tab_h + self.nav_h + self.find_h * bars
    }
}

struct App {
    proxy: EventLoopProxy<UserEvent>,
    window: Option<Window>,
    chrome: Option<WebView>,
    web_context: WebContext,
    tabs: Vec<Tab>,
    active_id: u64,
    next_id: u64,
    settings: Settings,
    config_dir: PathBuf,
    history: Vec<HistoryEntry>,
    bookmarks: Vec<Bookmark>,
    closed_tabs: Vec<ClosedTab>,
    system_dark: bool,
    dark: bool,
    /// The selected custom theme, if any (normal Tern only).
    theme: Option<themes::Theme>,
    /// Height of the suggestion list over the page, 0 when closed.
    drawer_px: f64,
    find_open: bool,
    find_query: String,
    find_status: String,
    icon_url: String,
    chrome_ready: bool,
    last_maximized: bool,
    /// The window is minimized and nothing in it is drawn.
    parked: bool,
    /// The page asked for fullscreen (video) / the user pressed F11.
    page_fullscreen: bool,
    user_fullscreen: bool,
    shown: bool,
    started: Instant,
    keymap: Keymap,
    pages: PageStore,
    pages_dirty: Cell<bool>,
    ui_dirty: Cell<bool>,
    library_dirty: Cell<bool>,
    last_state: RefCell<String>,
    /// The page slide in progress, if any.
    slide: RefCell<Option<Slide>>,
    /// The tab that was just closed, kept only while its page slides away.
    leaving_tab: RefCell<Option<Tab>>,
    history_dirty: bool,
    bookmarks_dirty: bool,
    saved_session: String,
    save_at: Option<Instant>,
    cookies_at: Option<Instant>,
    quit_at: Option<Instant>,
    browser_args: String,
    silent: Option<Silent>,
    silent_dir: Option<PathBuf>,
    /// A Silent Tern that was started for an assistant search: only a taskbar button at first.
    silent_quiet: bool,
    /// The Silent Tern window opened from here.
    silent_child: Option<Child>,
    assistant: AssistantPanel,
    /// Permissions, downloads, shortcuts, privacy numbers and website exceptions.
    more: More,
    /// Name of the profile this window uses.
    last_profile: String,
    /// Unlocked logins, or the locked state. The vault file is only read on unlock.
    passwords: passwords::Passwords,
    /// Update check / download state for tern://update.
    update: UpdatePanel,
    /// True while a quiet check started by Tern itself is running.
    update_auto: bool,
    update_auto_done: Cell<bool>,
    /// CLI / MCP mode: the hidden window and the page it is reading right now.
    headless: Option<Headless>,
    /// MCP mode: answer JSON-RPC lines from stdin.
    mcp: bool,
    /// MCP: stdin ended; end once the pending fetch (if any) has answered.
    mcp_closing: bool,
    /// The throwaway profile directory of a CLI / MCP run.
    cli_dir: Option<PathBuf>,
}

impl App {
    /// `silent` is the throwaway profile folder of a Silent Tern, its first address, and whether
    /// it starts as a taskbar button without taking the focus.
    fn new(
        proxy: EventLoopProxy<UserEvent>,
        silent: Option<(&Path, String, bool)>,
        headless: Option<Headless>,
        mcp: bool,
    ) -> Self {
        // `--headless` and `--mcp` never touch the user's profile or settings: a throwaway
        // directory in %TEMP% holds everything for the length of the run.
        let cli_dir = headless
            .is_some()
            .then(|| std::env::temp_dir().join(format!("tern-cli-{}-{:x}", std::process::id(), tools::random_u64())))
            .or_else(|| mcp.then(|| std::env::temp_dir().join(format!("tern-cli-{}-{:x}", std::process::id(), tools::random_u64()))));
        let config_dir = cli_dir.clone().unwrap_or_else(config::config_dir);
        let _ = std::fs::create_dir_all(&config_dir);
        let mut settings = if cli_dir.is_some() {
            Settings::default()
        } else {
            config::load_settings(&config_dir)
        };
        let (mut history, mut bookmarks) = (Vec::new(), Vec::new());
        let mut silent_settings = None;
        let profile = match &silent {
            Some((dir, _, _)) => {
                // Font and keyboard shortcuts come from the normal Tern, the rest is its own.
                let own = SilentSettings::load(&config_dir, &settings);
                own.apply(&mut settings);
                silent_settings = Some(own);
                settings.theme = "dark".into();
                settings.homepage = START_URL.into();
                settings.restore_session = false;
                dir.join("webview2")
            }
            None => {
                if cli_dir.is_none() {
                    history = config::load_history(&config_dir);
                    bookmarks = config::load_bookmarks(&config_dir);
                }
                config_dir.join("webview2")
            }
        };
        let _ = std::fs::create_dir_all(&profile);
        let icon_url = format!(
            "data:image/svg+xml;base64,{}",
            base64_encode(icon::svg(silent.is_some()).as_bytes())
        );

        let mut tabs: Vec<Tab> = Vec::new();
        let mut active_id = 1;
        let mut next_id = 1;
        if settings.restore_session {
            let session = config::load_session(&config_dir);
            let restored: Vec<SessionTab> = session
                .tabs
                .into_iter()
                .filter(|tab| !tab.url.trim().is_empty())
                .collect();
            if !restored.is_empty() {
                let active_index = session.active.min(restored.len() - 1);
                for (index, st) in restored.into_iter().enumerate() {
                    let id = next_id;
                    next_id += 1;
                    if index == active_index {
                        active_id = id;
                    }
                    let title = if st.title.trim().is_empty() {
                        initial_title(&st.url)
                    } else {
                        st.title
                    };
                    tabs.push(Tab::new(id, st.url, title, st.pinned));
                }
            }
        }
        if tabs.is_empty() {
            let id = next_id;
            next_id += 1;
            active_id = id;
            let url = silent.as_ref().map_or(String::new(), |(_, url, _)| url.clone());
            // A CLI / MCP run starts blank: no start page to load or race with.
            let url = if cli_dir.is_some() {
                "about:blank".to_string()
            } else if url.is_empty() {
                START_URL.to_string()
            } else {
                url
            };
            let title = initial_title(&url);
            tabs.push(Tab::new(id, url, title, false));
        }

        // Every start of the normal browser shows the start page and, if wanted, the tutorial.
        // Tabs of the last session stay; one of these that is already there is used.
        // Silent Tern does the same, unless it was opened for a website.
        let greet = silent.as_ref().is_none_or(|(_, url, quiet)| url.is_empty() && !quiet);
        if greet && cli_dir.is_none() {
            let mut ensure = |url: &str| match tabs.iter().find(|tab| tab.url == url) {
                Some(tab) => tab.id,
                None => {
                    let id = next_id;
                    next_id += 1;
                    tabs.push(Tab::new(id, url.to_string(), initial_title(url), false));
                    id
                }
            };
            active_id = ensure(START_URL);
            if settings.show_tutorial {
                ensure(TUTORIAL_URL);
            }
        }

        let web_context = WebContext::new(Some(profile));
        let more = More::new(&config_dir, &settings.download_dir, silent_settings, cli_dir.is_some());
        let custom_theme = if silent.is_some() || cli_dir.is_some() { None } else { themes::load(&settings.custom_theme) };
        if silent.is_none() && cli_dir.is_none() {
            themes::ensure_dir();
        }
        Self {
            theme: custom_theme,
            more,
            last_profile: String::new(),
            proxy,
            window: None,
            chrome: None,
            web_context,
            tabs,
            active_id,
            next_id,
            settings,
            config_dir,
            history,
            bookmarks,
            closed_tabs: Vec::new(),
            system_dark: true,
            dark: true,
            drawer_px: 0.0,
            find_open: false,
            find_query: String::new(),
            find_status: String::new(),
            icon_url,
            chrome_ready: false,
            last_maximized: false,
            parked: false,
            page_fullscreen: false,
            user_fullscreen: false,
            shown: false,
            started: Instant::now(),
            keymap: Keymap::default(),
            pages: PageStore::default(),
            pages_dirty: Cell::new(true),
            ui_dirty: Cell::new(true),
            library_dirty: Cell::new(true),
            last_state: RefCell::default(),
            slide: RefCell::new(None),
            leaving_tab: RefCell::new(None),
            history_dirty: false,
            bookmarks_dirty: false,
            saved_session: String::new(),
            save_at: None,
            cookies_at: None,
            quit_at: None,
            browser_args: BROWSER_ARGS.to_string(),
            silent: None,
            silent_dir: silent.as_ref().map(|(dir, _, _)| dir.to_path_buf()),
            silent_quiet: silent.is_some_and(|(_, _, quiet)| quiet),
            silent_child: None,
            passwords: passwords::Passwords::default(),
            update: UpdatePanel {
                phase: "idle",
                detail: String::new(),
                release: None,
                progress: 0,
                total: 0,
            },
            update_auto: false,
            update_auto_done: Cell::new(false),
            headless,
            mcp,
            mcp_closing: false,
            cli_dir,
            assistant: AssistantPanel {
                open: false,
                worker: None,
                phase: "offer",
                detail: String::new(),
                progress: 0,
                reasons: Vec::new(),
                messages: Vec::new(),
                dirty: Cell::new(true),
            },
        }
    }

    /// Draws a new time zone and starts Tor. Until Tor is ready there is no way out at all, because
    /// the browser engine only knows this one proxy.
    fn start_silent(&mut self, dir: &Path) {
        let persona = Persona::random();
        let tor_port = tools::free_port();
        // The engine only knows this one address. Without the router there are no exceptions.
        let rules = exceptions::load(&self.config_dir);
        let router = Router::start(tor_port, rules)
            .map_err(|err| eprintln!("tern: router error: {err}"))
            .ok();
        let port = router.as_ref().map_or(tor_port, |router| router.port);
        if let Some(router) = &router {
            let proxy = self.proxy.clone();
            router.watch(self.config_dir.clone(), move |list| {
                let _ = proxy.send_event(UserEvent::Exceptions(list));
            });
        }
        let routed = router.is_some();
        self.browser_args = format!("--autoplay-policy=no-user-gesture-required {}", persona.browser_args(port));
        self.silent = Some(Silent {
            persona: Rc::new(persona),
            tor: TorStatus::new("connect", 0, "Starting"),
            router,
        });
        let proxy = self.proxy.clone();
        tor::start(tor_port, dir.join("tor"), routed, move |status| {
            let _ = proxy.send_event(UserEvent::Tor(status));
        });
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                let (quiet, url) = match line.strip_prefix("quiet ") {
                    Some(url) => (true, url.to_string()),
                    None => (false, line),
                };
                let _ = proxy.send_event(UserEvent::OpenUrl { url, quiet });
            }
        });
    }

    /// Silent Tern only has its own built-in pages and encrypted websites.
    fn allowed_url(&self, url: &str) -> String {
        if self.silent.is_none() {
            return url.to_string();
        }
        match url.split_once("://") {
            Some(("https", _)) => url.to_string(),
            // Tor exits could read and change unencrypted pages. Onion sites are always encrypted.
            Some(("http", rest)) if !is_onion(url) => format!("https://{rest}"),
            Some(("http", _)) => url.to_string(),
            _ if SILENT_URLS.contains(&split_place(url).0.as_str()) => url.to_string(),
            _ => START_URL.to_string(),
        }
    }

    /// Opens a website (or just the window) in Silent Tern. `quiet` keeps the window in the
    /// background, as a taskbar button only, for searches the assistant makes for itself.
    fn open_silent(&mut self, url: &str, quiet: bool) {
        if self.silent.is_some() {
            self.new_tab(Some(url));
            return;
        }
        if !quiet && !self.may_quit() {
            return;
        }
        if let Some(child) = &mut self.silent_child {
            let alive = matches!(child.try_wait(), Ok(None));
            let line = if quiet { format!("quiet {url}") } else { url.to_string() };
            let sent = child.stdin.as_mut().is_some_and(|stdin| {
                writeln!(stdin, "{}", line.replace(['\r', '\n'], "")).and_then(|_| stdin.flush()).is_ok()
            });
            if alive && sent {
                if !quiet {
                    window_frame::allow_foreground(child.id());
                    // Opening Silent Tern is a switch: the normal Tern closes.
                    self.quit_soon();
                }
                return;
            }
        }
        let child = std::env::current_exe().and_then(|exe| {
            let mut command = Command::new(exe);
            command.arg("--silent").env(profiles::ENV, profiles::current(&config::base_dir()));
            if quiet {
                command.arg("--quiet");
            }
            command.arg(url).stdin(Stdio::piped()).creation_flags(0).spawn()
        });
        match child {
            Ok(child) => {
                if !quiet {
                    window_frame::allow_foreground(child.id());
                }
                self.silent_child = Some(child);
                if !quiet {
                    // Opening Silent Tern is a switch: the normal Tern closes.
                    self.quit_soon();
                }
            }
            Err(_) => self.toast("Silent Tern could not be started"),
        }
    }

    /// Saves everything and ends without needing the event loop at hand (Silent Tern taking
    /// over). Login cookies are kept first, which takes a moment.
    fn quit_soon(&mut self) {
        if self.quit_at.is_some() {
            return;
        }
        self.save_all();
        if let Some(window) = &self.window {
            window.set_visible(false);
        }
        if self.keep_cookies(true) {
            self.quit_at = Some(Instant::now() + Duration::from_secs(2));
        } else {
            let _ = self.proxy.send_event(UserEvent::Quit);
        }
    }

    fn on_tor(&mut self, status: TorStatus) {
        let Some(silent) = &mut self.silent else { return };
        let became_ready = status.phase == "ready" && silent.tor.phase != "ready";
        silent.tor = status;
        let js = format!("window.ternTor && ternTor({})", self.tor_json());
        for tab in &self.tabs {
            if let Some(view) = &tab.view {
                if tab.waiting || tab.url == START_URL || tab.url == SETTINGS_URL {
                    let _ = view.evaluate_script(&js);
                }
            }
        }
        self.pages_dirty.set(true);
        self.push_state();
        if became_ready {
            for idx in 0..self.tabs.len() {
                if std::mem::take(&mut self.tabs[idx].waiting) {
                    self.load_into_view(idx);
                }
            }
        }
    }

    fn tor_json(&self) -> Value {
        self.silent.as_ref().map_or(Value::Null, |silent| {
            json!({ "phase": silent.tor.phase, "progress": silent.tor.progress, "detail": silent.tor.detail })
        })
    }

    fn toggle_assistant(&mut self) {
        if self.silent.is_some() {
            self.toast("Tern Assistant is not available in Silent Tern");
            return;
        }
        self.leave_fullscreen();
        self.assistant.open = !self.assistant.open;
        let asked = self.settings.assistant_asked;
        let panel = &mut self.assistant;
        // The computer is checked every time, before anything is downloaded or started.
        if panel.open && !matches!(panel.phase, "download" | "busy") {
            panel.reasons = assistant::missing_specs();
            // The first time the panel opens it asks about reading the website you view,
            // before anything else happens.
            panel.phase = if !asked {
                "consent"
            } else if !panel.reasons.is_empty() {
                "unsupported"
            } else if assistant::installed() {
                "ready"
            } else {
                "offer"
            };
        }
        if !panel.open {
            // No panel, no local AI: the process ends now, the chat stays for the next open.
            if let Some(worker) = &panel.worker {
                worker.stop();
            }
            if panel.phase == "busy" {
                panel.phase = "ready";
                panel.detail.clear();
            }
        }
        panel.dirty.set(true);
        self.apply_bounds();
        self.push_state();
        if self.assistant.open {
            if let Some(chrome) = &self.chrome {
                let _ = chrome.focus();
            }
            self.chrome_eval("window.tern && tern.focusAssistant();");
            if self.assistant.phase == "ready" {
                self.ask_assistant(assistant::Request::Warm);
            }
        } else {
            self.focus_content();
        }
    }

    fn ask_assistant(&mut self, request: assistant::Request) {
        if self.silent.is_some() || matches!(self.assistant.phase, "unsupported" | "busy" | "download" | "consent") {
            return;
        }
        // Checked again here, whatever the panel shows.
        if !assistant::missing_specs().is_empty() {
            return;
        }
        match &request {
            assistant::Request::Install => self.assistant.phase = "download",
            assistant::Request::Ask { question, .. } => {
                if !assistant::installed() {
                    return;
                }
                self.assistant.messages.push(json!({ "from": "you", "text": question }));
                self.assistant.phase = "busy";
                self.assistant.detail = "Thinking".into();
            }
            assistant::Request::Clear => self.assistant.messages.clear(),
            assistant::Request::Warm => {}
            // The worker handle sends this itself when the panel closes.
            assistant::Request::Stop => return,
        }
        self.assistant.progress = 0;
        self.assistant.dirty.set(true);
        // With website access allowed, the text of the page in the active tab is read first
        // (only local, and never kept). The answer waits for it.
        if let assistant::Request::Ask { question, .. } = &request {
            if self.settings.assistant_page_access {
                let reading = match self.readable_page_view() {
                    Some(view) => {
                        let proxy = self.proxy.clone();
                        let question = question.clone();
                        view.evaluate_script_with_callback(PAGE_TEXT_JS, move |result| {
                            let _ = proxy.send_event(UserEvent::AssistantPage {
                                question: question.clone(),
                                result,
                            });
                        })
                        .is_ok()
                    }
                    None => false,
                };
                if reading {
                    self.assistant.detail = "Reading the page".into();
                    self.assistant.dirty.set(true);
                    self.push_state();
                    return;
                }
            }
        }
        self.push_state();
        let proxy = self.proxy.clone();
        let worker = self.assistant.worker.get_or_insert_with(|| {
            assistant::spawn(move |event| {
                let _ = proxy.send_event(UserEvent::Assistant(event));
            })
        });
        worker.send(request);
    }

    /// The view of the website in the active tab, if the assistant may read it.
    fn readable_page_view(&self) -> Option<&WebView> {
        if self.silent.is_some() {
            return None;
        }
        let tab = self.tabs.get(self.active_index()?)?;
        let web = tab.url.starts_with("https://") || tab.url.starts_with("http://");
        web.then_some(tab.view.as_ref()).flatten()
    }

    /// The page text arrived: send the question to the AI together with it.
    fn on_assistant_page(&mut self, question: String, result: String) {
        if !self.assistant.open || self.silent.is_some() {
            return;
        }
        let page = assistant::Page::from_json(&result);
        let proxy = self.proxy.clone();
        let worker = self.assistant.worker.get_or_insert_with(|| {
            assistant::spawn(move |event| {
                let _ = proxy.send_event(UserEvent::Assistant(event));
            })
        });
        worker.send(assistant::Request::Ask { question, page });
    }

    /// The user answered "Give Tern Assistant access to the websites you're viewing?".
    fn on_assistant_consent(&mut self, allow: bool) {
        if self.silent.is_some() {
            return;
        }
        self.settings.assistant_asked = true;
        self.settings.assistant_page_access = allow;
        config::save_settings(&self.config_dir, &self.settings);
        if self.assistant.open && !matches!(self.assistant.phase, "download" | "busy") {
            self.assistant.reasons = assistant::missing_specs();
            self.assistant.phase = if !self.assistant.reasons.is_empty() {
                "unsupported"
            } else if assistant::installed() {
                "ready"
            } else {
                "offer"
            };
        }
        self.assistant.dirty.set(true);
        self.push_state();
        if self.assistant.open && self.assistant.phase == "ready" {
            self.ask_assistant(assistant::Request::Warm);
        }
    }

    /// The eye button in the panel switches page reading on or off at any time.
    fn set_assistant_page_access(&mut self, on: bool) {
        if self.silent.is_some() {
            return;
        }
        self.settings.assistant_asked = true;
        self.settings.assistant_page_access = on;
        config::save_settings(&self.config_dir, &self.settings);
        self.assistant.dirty.set(true);
        self.push_state();
    }

    fn on_assistant(&mut self, event: assistant::Event) {
        self.assistant.dirty.set(true);
        match event {
            assistant::Event::Phase { phase, detail, progress } => {
                self.assistant.phase = phase;
                self.assistant.detail = detail;
                self.assistant.progress = progress;
            }
            assistant::Event::Reply { text, action } => {
                self.assistant.phase = "ready";
                if !self.assistant.open {
                    // The panel was closed while this answer was on its way. Drop it.
                    return;
                }
                let note = match &action {
                    Action::SearchSilent(url) => {
                        let host = url.split('/').nth(2).unwrap_or("");
                        format!("Opened {host} in Silent Tern")
                    }
                    Action::TernPage(page) => format!("Opened {page}"),
                    Action::OpenSilent(_) | Action::None => String::new(),
                };
                let mut message = json!({ "from": "tern", "text": text, "note": note });
                if let Action::OpenSilent(url) = &action {
                    // The user chooses where the website opens: normal Tern or Silent Tern.
                    let site = url.split('/').nth(2).unwrap_or("");
                    message["ask"] = json!({ "url": url, "site": site });
                }
                self.assistant.messages.push(message);
                match action {
                    // Waits for "Open in Tern" / "Silent Tern" in the chat.
                    Action::OpenSilent(_) => {}
                    // Searches the assistant makes for itself stay in the background.
                    Action::SearchSilent(url) => self.open_silent(&url, true),
                    Action::TernPage(page) => self.new_tab(Some(&format!("tern://{page}"))),
                    Action::None => {}
                }
            }
        }
    }

    /// The user closes the window. Running downloads would end with it.
    fn ask_quit(&mut self, event_loop: &ActiveEventLoop) {
        if self.may_quit() {
            self.quit(event_loop);
        }
    }

    /// Saves everything and ends. Login cookies are kept first, which takes a moment.
    fn quit(&mut self, event_loop: &ActiveEventLoop) {
        if self.quit_at.is_some() {
            return;
        }
        self.save_all();
        if let Some(window) = &self.window {
            window.set_visible(false);
        }
        if self.keep_cookies(true) {
            self.quit_at = Some(Instant::now() + Duration::from_secs(2));
        } else {
            event_loop.exit();
        }
    }

    fn keep_cookies(&self, then_quit: bool) -> bool {
        let Some(chrome) = &self.chrome else { return false };
        if self.silent.is_some() || !self.settings.restore_session {
            return false;
        }
        let proxy = self.proxy.clone();
        let done = move || {
            if then_quit {
                let _ = proxy.send_event(UserEvent::Quit);
            }
        };
        view_events::keep_session_cookies(chrome, done).is_ok()
    }

    fn update_keymap(&self) {
        let mut map = self.keymap.borrow_mut();
        map.clear();
        map.insert("f5".into(), "reload".into());
        map.insert("ctrl+f5".into(), "reload".into());
        for (action, combo) in &self.settings.keybindings {
            map.insert(combo.trim().to_lowercase(), action.clone());
        }
    }

    fn resolve_dark(&self) -> bool {
        if let Some(theme) = &self.theme {
            return theme.dark;
        }
        match self.settings.theme.as_str() {
            "light" => false,
            "dark" => true,
            _ => self.system_dark,
        }
    }

    fn metrics(&self) -> Metrics {
        let scale = self.settings.ui_scale.clamp(0.75, 1.5);
        let compact = self.settings.compact_mode;
        let (tab_h, nav_h, find_h, status_h) = if compact {
            (COMPACT_TAB_H, COMPACT_NAV_H, COMPACT_FIND_H, COMPACT_STATUS_H)
        } else {
            (TAB_H, NAV_H, FIND_H, STATUS_H)
        };
        Metrics {
            tab_h: tab_h * scale,
            nav_h: nav_h * scale,
            find_h: find_h * scale,
            status_h: status_h * scale,
        }
    }

    fn window_logical_size(&self) -> (f64, f64) {
        let Some(window) = self.window.as_ref() else {
            return (1.0, 1.0);
        };
        let scale = window.scale_factor();
        let size = window.inner_size().to_logical::<f64>(scale);
        (size.width.max(1.0), size.height.max(1.0))
    }

    fn assistant_width(&self) -> f64 {
        if self.assistant.open {
            (ASSISTANT_W * self.settings.ui_scale.clamp(0.75, 1.5)).round()
        } else {
            0.0
        }
    }

    fn is_fullscreen(&self) -> bool {
        self.page_fullscreen || self.user_fullscreen
    }

    fn content_rect(&self) -> Rect {
        let (width, height) = self.window_logical_size();
        let (top, bottom, side) = if self.is_fullscreen() {
            (0.0, 0.0, 0.0)
        } else {
            let m = self.metrics();
            (m.top_h(self.bars()), m.status_h, self.assistant_width())
        };
        let width = (width - side).max(1.0);
        Rect {
            position: LogicalPosition::new(0.0, top).into(),
            size: WryLogicalSize::new(width, (height - top - bottom).max(1.0)).into(),
        }
    }

    fn apply_bounds(&self) {
        // A resize or an opened panel ends a running slide; both pages go back to the slot.
        self.stop_slide();
        let (width, height) = self.window_logical_size();
        if let Some(chrome) = &self.chrome {
            let chrome_rect = Rect {
                position: LogicalPosition::new(0.0, 0.0).into(),
                size: WryLogicalSize::new(width, height).into(),
            };
            if let Err(err) = chrome.set_bounds(chrome_rect) {
                eprintln!("tern: chrome bounds error: {err}");
            }
        }
        if let Some(view) = self.active_view() {
            if let Err(err) = view.set_bounds(self.content_rect()) {
                eprintln!("tern: content bounds error: {err}");
            }
        }
        self.apply_clip();
    }

    /// Makes room for the suggestion list, which hangs over the top of the page.
    fn apply_clip(&self) {
        let (Some(window), Some(view)) = (&self.window, self.active_view()) else {
            return;
        };
        let bars_h = self.metrics().find_h * self.bars();
        let px = (self.drawer_px - bars_h).max(0.0) * window.scale_factor();
        view_events::clip_top(view, px.round() as i32);
    }

    fn set_drawer(&mut self, px: f64) {
        let px = if px.is_finite() { px.max(0.0) } else { 0.0 };
        if px != self.drawer_px {
            self.drawer_px = px;
            self.apply_clip();
        }
    }

    fn update_fullscreen(&mut self) {
        let on = self.is_fullscreen();
        if let Some(window) = &self.window {
            if on != window.fullscreen().is_some() {
                window.set_fullscreen(on.then_some(Fullscreen::Borderless(None)));
            }
        }
        self.apply_bounds();
    }

    fn leave_fullscreen(&mut self) {
        if self.is_fullscreen() {
            self.page_fullscreen = false;
            self.user_fullscreen = false;
            self.update_fullscreen();
        }
    }

    fn active_index(&self) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == self.active_id)
    }

    fn active_view(&self) -> Option<&WebView> {
        self.active_index()
            .and_then(|idx| self.tabs.get(idx))
            .and_then(|tab| tab.view.as_ref())
    }

    fn index_of(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == id)
    }

    fn page_html(&self, url: &str) -> String {
        let (theme_vars, theme_css) = match &self.theme {
            Some(theme) if self.silent.is_none() => (theme.css_vars(), theme.page_css.as_str()),
            _ => (String::new(), ""),
        };
        let ctx = PageContext {
            dark: self.dark,
            icon_url: &self.icon_url,
            font_family: &self.settings.font_family,
            ui_scale: self.settings.ui_scale,
            compact: self.settings.compact_mode,
            silent: self.silent.is_some(),
            theme_vars: &theme_vars,
            theme_css,
        };
        // Also if a website asks for one of the others by its inner address.
        let url = if self.silent.is_some() && !SILENT_URLS.contains(&url) { START_URL } else { url };
        match url {
            SETTINGS_URL if self.silent.is_some() => pages::silent_settings_page(&ctx),
            SETTINGS_URL => pages::settings_page(
                &ctx,
                &self.settings,
                &self.config_dir.to_string_lossy(),
            ),
            HISTORY_URL => pages::history_page(&ctx, &self.history),
            BOOKMARKS_URL => pages::bookmarks_page(&ctx, &self.bookmarks),
            PASSWORDS_URL => {
                let entries: Vec<(&str, &str, &str)> = self
                    .passwords
                    .entries()
                    .iter()
                    .map(|entry| (entry.site.as_str(), entry.username.as_str(), entry.password.as_str()))
                    .collect();
                pages::passwords_page(
                    &ctx,
                    passwords::exists(&self.config_dir),
                    self.passwords.unlocked(),
                    &entries,
                )
            }
            UPDATE_URL => pages::update_page(&ctx, &self.update_json()),
            MEMORY_URL => pages::memory_page(&ctx),
            DOWNLOADS_URL => pages::downloads_page(&ctx),
            SHORTCUTS_URL => pages::shortcuts_page(&ctx),
            PRIVACY_URL => pages::privacy_page(&ctx),
            TUTORIAL_URL => pages::tutorial_page(&ctx, &self.settings),
            _ if self.silent.is_some() => {
                let summary = self.silent.as_ref().map(|silent| silent.persona.summary()).unwrap_or_default();
                pages::silent_page(&ctx, &self.settings.search_engine, &summary, &self.tor_json(), &self.direct_domains())
            }
            _ => pages::start_page(
                &ctx,
                &self.settings.search_engine,
                &self.bookmarks,
                &self.more.shortcuts.items,
            ),
        }
    }

    /// Renders the tern:// pages again if their data changed.
    fn publish_pages(&self) {
        if self.pages_dirty.replace(false) {
            let mut store = self.pages.lock().unwrap();
            for url in INTERNAL_URLS {
                store.insert(url, self.page_html(url));
            }
        }
    }

    fn page_hash(&self, url: &str) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.pages.lock().unwrap().get(url).hash(&mut hasher);
        hasher.finish()
    }

    fn content_init_script(&self) -> String {
        let keymap = serde_json::to_string(&self.settings.keybindings)
            .unwrap_or_else(|_| "{}".to_string());
        CONTENT_INIT_SCRIPT
            .replace("__KEYMAP__", &keymap)
            .replace("__BLOCK__", if self.settings.block_trackers { "true" } else { "false" })
        .replace("__SHOWBARS__", if self.settings.show_scrollbars { "true" } else { "false" })
        .replace("__TRACKERS__", &json!(privacy::TRACKERS).to_string())
        // Never in Silent Tern: there a security check is up to the user or a website exception.
        .replace("__CAPTCHA__", if self.settings.captcha_helper && self.silent.is_none() { "true" } else { "false" })
    }

    /// Websites without a background of their own expect white, whatever the browser theme is.
    fn page_bg_color(&self, url: &str) -> (u8, u8, u8, u8) {
        if is_internal_url(url) {
            self.content_bg_color()
        } else {
            (255, 255, 255, 255)
        }
    }

    fn content_bg_color(&self) -> (u8, u8, u8, u8) {
        // Matches the toolbar colour in ui/chrome.html and the page background in pages.rs.
        if self.dark {
            (31, 31, 31, 255)
        } else {
            (248, 248, 248, 255)
        }
    }

    fn state_json(&self) -> Value {
        let active_index = self.active_index().unwrap_or(0);
        let active_tab = self.tabs.get(active_index);
        let active_url = active_tab
            .map(|tab| tab.url.clone())
            .unwrap_or_else(|| START_URL.to_string());
        let active_title = active_tab
            .map(|tab| tab.title.clone())
            .unwrap_or_else(|| BRAND.to_string());
        let tabs: Vec<Value> = self
            .tabs
            .iter()
            .map(|tab| {
                json!({
                    "id": tab.id,
                    "url": tab.url,
                    "title": tab.title,
                    "pinned": tab.pinned,
                    "audible": tab.audible,
                    "muted": tab.muted,
                    "loading": tab.loading,
                    "suspended": tab.suspended,
                    "asleep": tab.asleep,
                    "zoom": tab.zoom,
                    "favicon": tab.favicon,
                    "active": tab.id == self.active_id,
                })
            })
            .collect();
        let m = self.metrics();
        let bookmarked = self.bookmarks.iter().any(|bm| bm.url == active_url);
        let loading = active_tab.map(|tab| tab.loading).unwrap_or(false);
        let zoom = active_tab.map(|tab| tab.zoom).unwrap_or(1.0);
        let maximized = self
            .window
            .as_ref()
            .map(|window| window.is_maximized())
            .unwrap_or(false);
        let font_family = if self.settings.font_family.trim().is_empty() {
            "\"Segoe UI\", system-ui, \"Helvetica Neue\", Arial, sans-serif".to_string()
        } else {
            format!(
                "\"{}\", \"Segoe UI\", system-ui, Arial, sans-serif",
                self.settings.font_family.replace('"', "")
            )
        };
        json!({
            "tabs": tabs,
            "active": self.active_id,
            "active_index": active_index,
            "url": active_url,
            "title": active_title,
            "theme": if self.dark { "dark" } else { "light" },
            "theme_custom": self.theme.as_ref().filter(|_| self.silent.is_none()).map(themes::Theme::chrome_json),
            "find_open": self.find_open,
            "find_query": self.find_query,
            "find_status": self.find_status,
            "loading": loading,
            "can_back": active_tab.is_some_and(Tab::has_back),
            "can_forward": active_tab.is_some_and(Tab::has_forward),
            "bookmarked": bookmarked,
            "zoom": zoom,
            "maximized": maximized,
            "keybindings": self.settings.keybindings,
            "font_family": font_family,
            "ui_scale": self.settings.ui_scale,
            "compact": self.settings.compact_mode,
            "search_engine": self.settings.search_engine,
            "silent": self.silent.is_some(),
            "tor": self.tor_json(),
            "assistant_open": self.assistant.open,
            "prompt": self.prompt_json(),
            "direct": active_tab.is_some_and(|tab| self.is_direct(&tab.url)),
            "downloads": self.more.hub.borrow().active(),
            "downloads_on": self.more.hub.borrow().allowed,
            "profile": self.last_profile,
            "layout": {
                "assistant_w": self.assistant_width(),
                "tab_h": m.tab_h,
                "nav_h": m.nav_h,
                "find_h": m.find_h,
                "status_h": m.status_h,
            },
        })
    }

    /// Marks the window chrome as outdated. It is updated once per event loop round.
    fn push_state(&self) {
        self.ui_dirty.set(true);
    }

    fn flush_ui(&self) {
        let Some(chrome) = self.chrome.as_ref().filter(|_| self.chrome_ready) else {
            return;
        };
        let mut js = String::new();
        // History and bookmarks are big and change rarely, so they travel separately.
        if self.library_dirty.replace(false) {
            let history: Vec<Value> = self
                .history
                .iter()
                .take(200)
                .map(|entry| json!({ "url": entry.url, "title": entry.title }))
                .collect();
            let bookmarks: Vec<Value> = self
                .bookmarks
                .iter()
                .take(200)
                .map(|bm| json!({ "url": bm.url, "title": bm.title }))
                .collect();
            let library = json!({ "history": history, "bookmarks": bookmarks });
            js.push_str(&format!("tern.updateLibrary({library});"));
        }
        if self.assistant.open && self.assistant.dirty.replace(false) {
            let panel = &self.assistant;
            let data = json!({
                "phase": panel.phase,
                "detail": panel.detail,
                "progress": panel.progress,
                "reasons": panel.reasons,
                "messages": panel.messages,
                "page_access": self.settings.assistant_page_access,
            });
            js.push_str(&format!("tern.updateAssistant({data});"));
        }
        if self.ui_dirty.replace(false) {
            let state = self.state_json().to_string();
            if state != *self.last_state.borrow() {
                js.push_str(&format!("tern.updateState({state});"));
                self.last_state.replace(state);
            }
        }
        if !js.is_empty() {
            if let Err(err) = chrome.evaluate_script(&js) {
                eprintln!("tern: state update error: {err}");
            }
        }
    }

    fn chrome_eval(&self, script: &str) {
        self.flush_ui();
        if let Some(chrome) = &self.chrome {
            if let Err(err) = chrome.evaluate_script(script) {
                eprintln!("tern: chrome script error: {err}");
            }
        }
    }

    fn toast(&self, message: &str) {
        self.chrome_eval(&format!(
            "window.tern && tern.toast({});",
            json_string(message)
        ));
    }

    fn update_window_title(&self) {
        if let Some(window) = &self.window {
            let title = self
                .active_index()
                .and_then(|idx| self.tabs.get(idx))
                .filter(|tab| tab.url != START_URL)
                .map(|tab| tab.title.trim())
                .filter(|title| !title.is_empty())
                .unwrap_or("");
            let brand = if self.silent.is_some() { "Silent Tern" } else { BRAND };
            let full = if title.is_empty() {
                brand.to_string()
            } else {
                format!("{title} - {brand}")
            };
            window.set_title(&full);
        }
    }

    fn build_content_view(&mut self, index: usize) -> bool {
        let Some(window) = self.window.as_ref() else {
            return false;
        };
        let Some(tab) = self.tabs.get(index) else {
            return false;
        };
        let tab_id = tab.id;
        let url = tab.url.clone();
        let address = tab.address();
        let zoom = tab.zoom;
        let muted = tab.muted;
        let rect = self.content_rect();
        let init_script = self.content_init_script();
        self.publish_pages();
        let page_hash = self.page_hash(&url);
        let pages = self.pages.clone();
        let keymap = self.keymap.clone();
        let proxy_view = self.proxy.clone();
        let dark = self.dark;
        let bg = self.page_bg_color(&url);

        let proxy_ipc = self.proxy.clone();
        let proxy_title = self.proxy.clone();
        let proxy_nav = self.proxy.clone();
        let proxy_load = self.proxy.clone();

        let silent = self.silent.as_ref().map(|silent| silent.persona.clone());
        let is_silent = silent.is_some();
        let proxy_http = self.proxy.clone();
        // All views share the environment of the window chrome.
        let environment = self.chrome.as_ref().map(|chrome| chrome.environment());
        let mut builder = WebViewBuilder::new_with_web_context(&mut self.web_context);
        if let Some(environment) = environment {
            builder = builder.with_environment(environment);
        }
        let router = self.silent.as_ref().and_then(|silent| silent.router.clone());
        if let Some(persona) = &silent {
            builder = builder
                .with_incognito(true)
                .with_general_autofill_enabled(false)
                .with_initialization_script(persona.script())
                .with_permission_handler(|_| PermissionResponse::Deny);
        }
        // A silent view must not load anything before its time zone is in place.
        let first_url = if is_silent { "about:blank".to_string() } else { address };
        let builder = builder
            .with_initialization_script(init_script)
            .with_browser_accelerator_keys(false)
            .with_hotkeys_zoom(true)
            .with_additional_browser_args(&self.browser_args)
            .with_theme(wry_theme(dark))
            .with_url(first_url)
            .with_visible(false)
            .with_focused(false)
            .with_bounds(rect)
            .with_autoplay(true)
            .with_background_color(bg)
            .with_ipc_handler(move |request| {
                let _ = proxy_ipc.send_event(UserEvent::Ipc {
                    tab: Some(tab_id),
                    trusted: is_internal_url(&from_webview_url(&request.uri().to_string())),
                    body: request.body().clone(),
                });
            })
            .with_custom_protocol(PAGE_SCHEME.to_string(), move |_, request| {
                let url = format!("tern://{}", request.uri().host().unwrap_or(""));
                let page = match request.uri().path() {
                    "/" => pages.lock().unwrap().get(url.as_str()).cloned(),
                    _ => None,
                };
                wry::http::Response::builder()
                    .status(if page.is_some() { 200 } else { 404 })
                    .header("Content-Type", "text/html; charset=utf-8")
                    .header("Cache-Control", "no-store")
                    .header("X-Frame-Options", "DENY")
                    .body(page.unwrap_or_default().into_bytes().into())
                    .unwrap_or_default()
            })
            .with_document_title_changed_handler(move |title| {
                let _ = proxy_title.send_event(UserEvent::Title { tab: tab_id, title });
            })
            .with_navigation_handler(move |url| {
                let internal = is_internal_url(&from_webview_url(&url));
                if is_silent && !internal && !url.starts_with("https://") && url != "about:blank" && !is_onion(&url) {
                    if url.starts_with("http://") {
                        let event = ViewEvent::Http(url);
                        let _ = proxy_http.send_event(UserEvent::View { tab: tab_id, event });
                    }
                    return false;
                }
                if let Some(router) = router.as_ref().filter(|_| !internal && is_web_url(&url)) {
                    // Before the first request, so it already takes the route of this website.
                    router.visit(&exceptions::host_of(&url));
                }
                let _ = proxy_nav.send_event(UserEvent::Load { tab: tab_id, started: !internal });
                true
            })
            .with_on_page_load_handler(move |event, _url| {
                if matches!(event, PageLoadEvent::Finished) {
                    let _ = proxy_load.send_event(UserEvent::Load { tab: tab_id, started: false });
                }
            })
            // Windows become tabs, see `on_new_window`.
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny);

        match builder.build_as_child(window) {
            Ok(view) => {
                if zoom != 1.0 {
                    let _ = view.zoom(zoom);
                }
                if muted {
                    view_events::set_muted(&view, true);
                }
                let emit = move |event| {
                    let _ = proxy_view.send_event(UserEvent::View { tab: tab_id, event });
                };
                if let Err(err) = view_events::attach(&view, keymap, emit) {
                    eprintln!("tern: view events error: {err}");
                }
                self.attach_features(&view, tab_id);
                let mut prepared = true;
                if let Some(persona) = silent {
                    prepared = false;
                    let proxy = self.proxy.clone();
                    let done = move || {
                        let event = ViewEvent::Prepared;
                        let _ = proxy.send_event(UserEvent::View { tab: tab_id, event });
                    };
                    if let Err(err) = view_events::prepare(&view, persona, done) {
                        // Rather no page than one that skips Tor.
                        eprintln!("tern: silent prepare error: {err}");
                        self.toast("This WebView2 Runtime is too old for Silent Tern");
                        return false;
                    }
                }
                // The controller renders from now on; only the window is shown and hidden.
                view_events::enable_controller(&view);
                if let Some(tab) = self.tabs.get_mut(index) {
                    tab.view = Some(view);
                    tab.suspended = false;
                    tab.asleep = false;
                    tab.frozen = false;
                    tab.keep = false;
                    tab.retry_at = None;
                    tab.page_hash = page_hash;
                    tab.prepared = prepared;
                }
                true
            }
            Err(err) => {
                eprintln!("tern: failed to create tab webview: {err}");
                self.toast("Could not create page view. Is WebView2 installed?");
                false
            }
        }
    }

    fn load_into_view(&mut self, index: usize) {
        let url = match self.tabs.get(index) {
            Some(tab) => tab.url.clone(),
            None => return,
        };
        self.wake(index);
        self.publish_pages();
        let page_hash = self.page_hash(&url);
        let offline = self.silent.as_ref().is_some_and(|silent| silent.tor.phase != "ready") && !self.is_direct(&url);
        let tab = &mut self.tabs[index];
        if !tab.prepared {
            // Continues with ViewEvent::Prepared.
            return;
        }
        tab.page_hash = page_hash;
        // Show the connection progress first and go on when Tor is ready.
        tab.waiting = offline && !is_internal_url(&url);
        let address = if tab.waiting { to_webview_url(START_URL) } else { tab.address() };
        if let Some(view) = &tab.view {
            if let Err(err) = view.load_url(&address) {
                eprintln!("tern: navigation error: {err}");
            }
        }
    }

    fn activate_views(&mut self) {
        let Some(active_idx) = self.active_index() else {
            return;
        };
        // Show the new page before hiding the old one, so nothing flashes in between.
        let rect = self.content_rect();
        if let Some(view) = &self.tabs[active_idx].view {
            let _ = view.set_bounds(rect);
            let _ = view.set_memory_usage_level(MemoryUsageLevel::Normal);
            view_events::show(view, true);
            let _ = view.focus();
        }
        for (index, tab) in self.tabs.iter().enumerate() {
            if let Some(view) = tab.view.as_ref().filter(|_| index != active_idx) {
                view_events::show(view, false);
                if !tab.audible && !tab.pinned {
                    let _ = view.set_memory_usage_level(MemoryUsageLevel::Low);
                }
            }
        }
    }

    /// Builds the active tab's page view, or reloads a built-in page whose data changed.
    fn prepare_current(&mut self) {
        let Some(idx) = self.active_index() else {
            return;
        };
        self.route_active();
        self.wake(idx);
        if self.tabs[idx].view.is_none() {
            self.build_content_view(idx);
        } else if is_internal_url(&self.tabs[idx].url) && self.tabs[idx].url != SETTINGS_URL {
            // The history, bookmarks or theme may have changed since this page was shown.
            self.publish_pages();
            if self.page_hash(&self.tabs[idx].url) != self.tabs[idx].page_hash {
                self.load_into_view(idx);
            }
        }
        self.tabs[idx].last_active = Instant::now();
    }

    fn activate_current(&mut self) {
        self.prepare_current();
        self.activate_views();
        self.update_window_title();
        self.push_state();
    }

    fn switch_to(&mut self, new_id: u64) {
        self.switch_with_dir(new_id, None);
    }

    /// Switches to the tab. When both pages exist the new page slides in over the old one:
    /// leftwards for a tab on the left, rightwards for a tab on the right. `force_dir` picks
    /// the direction directly (a new tab comes in from the right, like the tab strip grows).
    fn switch_with_dir(&mut self, new_id: u64, force_dir: Option<f64>) {
        if new_id == self.active_id {
            return;
        }
        self.stop_slide();
        let now = Instant::now();
        let old_id = self.active_id;
        let old_index = self.active_index();
        let old_has_view = old_index.is_some_and(|idx| self.tabs[idx].view.is_some());
        if let Some(idx) = old_index {
            self.tabs[idx].last_active = now;
        }
        self.reset_overlays();
        self.active_id = new_id;
        self.prepare_current();
        let new_index = self.active_index();
        let slide_pair = match (old_index, new_index) {
            (Some(old), Some(new)) if old_has_view && old != new => Some((old, new)),
            _ => None,
        }
        .filter(|(old, new)| self.tabs[*old].view.is_some() && self.tabs[*new].view.is_some());
        if let Some((old, new)) = slide_pair {
            let dir = force_dir.unwrap_or(if new < old { 1.0 } else { -1.0 });
            // With the assistant panel open, a page entering from the right would have to
            // cross the panel. Then the old page slides away instead and the new one waits
            // underneath. Every other case is the new page sliding over the old one.
            let over = !(self.assistant_width() > 0.0 && dir > 0.0);
            if let (Some(old_view), Some(new_view)) = (self.tabs[old].view.as_ref(), self.tabs[new].view.as_ref()) {
                view_events::show(old_view, true);
                let _ = old_view.set_memory_usage_level(MemoryUsageLevel::Normal);
                let _ = new_view.set_memory_usage_level(MemoryUsageLevel::Normal);
                view_events::raise(if over { new_view } else { old_view });
                // Scrollbars stay out of the way while pages slide.
                let _ = old_view.evaluate_script(SLIDE_BARS_HIDE);
                let _ = new_view.evaluate_script(SLIDE_BARS_HIDE);
            }
            *self.slide.borrow_mut() = Some(Slide { old_id, new_id, start: now, dir, over });
            if over {
                // Place the page just outside the slot; the first placement also gives it
                // the current size, the following frames only move it.
                self.apply_slide(0.0, true);
            } else if let Some(view) = self.tabs[new].view.as_ref() {
                // The new page waits in the slot underneath the old one.
                let _ = view.set_bounds(self.content_rect());
            }
            if let Some(view) = self.tabs[new].view.as_ref() {
                view_events::show(view, true);
                let _ = view.focus();
            }
        } else {
            self.activate_views();
        }
        self.update_window_title();
        self.push_state();
    }

    /// Puts the moving page of a slide at `done` (0 = start, 1 = landed). `place` sets position
    /// and size once (through wry); every later frame only moves the window itself, which is
    /// cheap and does not make the page repaint its edge. No window region is involved: the
    /// moving page always leaves the window or the content area by itself.
    fn apply_slide(&self, done: f64, place: bool) {
        let Some((old_id, new_id, dir, over)) = self.slide.borrow().as_ref().map(|s| (s.old_id, s.new_id, s.dir, s.over))
        else {
            return;
        };
        // Over-slide: the new page moves. Otherwise the old page moves; when its tab was just
        // closed it is no longer in `tabs` and waits in `leaving_tab` instead.
        let leaving_guard = self.leaving_tab.borrow();
        let view = if over {
            self.index_of(new_id).and_then(|idx| self.tabs[idx].view.as_ref())
        } else if let Some(leaving) = leaving_guard.as_ref().and_then(|tab| tab.view.as_ref()) {
            Some(leaving)
        } else {
            self.index_of(old_id).and_then(|idx| self.tabs[idx].view.as_ref())
        };
        let Some(view) = view else {
            return;
        };
        let (win_w, win_h) = self.window_logical_size();
        let m = self.metrics();
        let top = m.top_h(self.bars());
        let w = (win_w - self.assistant_width()).max(1.0);
        let h = (win_h - top - m.status_h).max(1.0);
        let shift = w * done;
        // Moving left (dir > 0): pages come in from the right or leave to the left. Over-slide:
        // the new page travels from outside the slot to 0; otherwise the old page travels from
        // 0 out past the slot edge.
        let x = if over {
            if dir > 0.0 { w - shift } else { shift - w }
        } else if dir > 0.0 {
            -shift
        } else {
            shift
        };
        if place {
            let rect = Rect {
                position: LogicalPosition::new(x, top).into(),
                size: WryLogicalSize::new(w, h).into(),
            };
            let _ = view.set_bounds(rect);
        } else {
            let scale = self.window.as_ref().map(|window| window.scale_factor()).unwrap_or(1.0);
            view_events::move_view(view, (x * scale).round() as i32, (top * scale).round() as i32);
        }
    }

    /// Advances the slide; returns when the next frame is due (None when there is no slide).
    fn tick_slide(&self) -> Option<Instant> {
        let start = self.slide.borrow().as_ref()?.start;
        let p = (start.elapsed().as_secs_f64() / SLIDE_TIME).min(1.0);
        if p >= 1.0 {
            self.stop_slide();
            return None;
        }
        // Ease in and out. A fast start (ease-out) made the first frame land deep inside the
        // slot, which read as a flicker at the edge the page comes in from; now the page creeps
        // out of the edge, speeds up and lands gently.
        let eased = if p < 0.5 {
            4.0 * p * p * p
        } else {
            1.0 - (-2.0 * p + 2.0).powi(3) / 2.0
        };
        self.apply_slide(eased, false);
        Some(Instant::now() + Duration::from_millis(8))
    }

    /// Ends a slide: the new page fills the slot for good, the old one goes back to sleep.
    /// Also used when something interrupts the slide half way (resize, another switch...).
    fn stop_slide(&self) {
        let Some(slide) = self.slide.borrow_mut().take() else {
            return;
        };
        let rect = self.content_rect();
        if let Some(idx) = self.index_of(slide.old_id) {
            if let Some(view) = self.tabs[idx].view.as_ref() {
                let _ = view.set_bounds(rect);
                view_events::clip_top(view, 0);
                let _ = view.evaluate_script(SLIDE_BARS_SHOW);
                if slide.old_id != self.active_id {
                    view_events::show(view, false);
                    if !self.tabs[idx].audible && !self.tabs[idx].pinned {
                        let _ = view.set_memory_usage_level(MemoryUsageLevel::Low);
                    }
                }
            }
        }
        if let Some(idx) = self.index_of(slide.new_id) {
            if let Some(view) = self.tabs[idx].view.as_ref() {
                let _ = view.set_bounds(rect);
                view_events::clip_top(view, 0);
                let _ = view.evaluate_script(SLIDE_BARS_SHOW);
            }
        }
        // A page that was sliding away because its tab closed is gone for good now.
        self.leaving_tab.borrow_mut().take();
        self.apply_clip();
    }

    /// Sets up `--headless` (load the URL at once) or `--mcp` (read JSON-RPC lines from stdin).
    fn start_cli(&mut self) {
        if self.mcp {
            let proxy = self.proxy.clone();
            std::thread::spawn(move || {
                use std::io::BufRead;
                let stdin = std::io::stdin();
                for line in stdin.lock().lines() {
                    let Ok(line) = line else { break };
                    if proxy.send_event(UserEvent::McpLine(line)).is_err() {
                        return;
                    }
                }
                let _ = proxy.send_event(UserEvent::McpEnd);
            });
            return;
        }
        let Some(url) = self.headless.as_ref().map(|job| job.url.clone()) else {
            return;
        };
        self.navigate_tab_input(0, &url);
        if let Some(job) = self.headless.as_mut() {
            job.tab = self.tabs.first().map(|tab| tab.id);
        }
    }

    /// The hidden page's text arrived: print it (`--headless`) or answer the MCP call.
    fn on_headless_page(&mut self, result: String, event_loop: &ActiveEventLoop) {
        let Some(mut job) = self.headless.take() else { return };
        let mut page: Value = serde_json::from_str(&result).unwrap_or(Value::Null);
        // wry hands back a JS string result JSON-encoded, so the object arrives as a string.
        if let Some(inner) = page.as_str() {
            page = serde_json::from_str(inner).unwrap_or(Value::Null);
        }
        let read_url = page["url"].as_str().unwrap_or("").to_string();
        let title = page["title"].as_str().unwrap_or("").to_string();
        let text = page["text"].as_str().unwrap_or("").to_string();
        // The finished event of the previous blank document, or of a navigation that has
        // committed but not been parsed yet, can arrive first. Arm again and let the next
        // finished event read the real page (a few retries, then take what there is).
        if (read_url.is_empty() || read_url == "about:blank" || (title.is_empty() && text.is_empty())) && job.tries < 5 {
            job.tries += 1;
            job.asked = false;
            self.headless = Some(job);
            return;
        }
        let url = page["url"].as_str().unwrap_or(&job.url).to_string();
        if let Some(id) = job.mcp_id {
            let answer = if title.is_empty() && text.is_empty() {
                format!("{url}\n\nThe page is empty or could not be read.")
            } else {
                format!("{title}\n{url}\n\n{text}")
            };
            self.mcp_result(&id, json!({ "content": [ { "type": "text", "text": answer } ] }));
            if self.mcp_closing {
                event_loop.exit();
            }
            return;
        }
        if job.json {
            write_cli_output(&json!({ "url": url, "title": title, "text": text }).to_string());
        } else if title.is_empty() && text.is_empty() {
            write_cli_output(&url);
        } else {
            write_cli_output(&format!("{title}\n{url}\n\n{text}"));
        }
        event_loop.exit();
    }

    fn mcp_write(&self, message: &Value) {
        write_cli_output(&message.to_string());
    }

    fn mcp_result(&self, id: &Value, result: Value) {
        self.mcp_write(&json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }

    fn mcp_error(&self, id: &Value, code: i64, message: &str) {
        self.mcp_write(&json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }));
    }

    /// One JSON-RPC line from stdin: the small MCP server an agent launches with `tern --mcp`.
    fn on_mcp_line(&mut self, line: &str) {
        if !self.mcp {
            return;
        }
        let Ok(value) = serde_json::from_str::<Value>(line.trim()) else {
            return;
        };
        let method = value["method"].as_str().unwrap_or("");
        // Notifications (no id) need no answer.
        let Some(id) = value.get("id").cloned() else {
            return;
        };
        match method {
            "initialize" => self.mcp_result(
                &id,
                json!({
                    "protocolVersion": "2024-11-05",
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "tern", "version": update::current() }
                }),
            ),
            "ping" => self.mcp_result(&id, json!({})),
            "tools/list" => self.mcp_result(
                &id,
                json!({ "tools": [ {
                    "name": "fetch_page",
                    "description": "Opens a web page in the Tern browser engine (hidden window, separate throwaway profile, nothing kept) and returns its title, address and visible text.",
                    "inputSchema": {
                        "type": "object",
                        "properties": { "url": { "type": "string", "description": "http or https address" } },
                        "required": ["url"]
                    }
                } ] }),
            ),
            "tools/call" => self.on_mcp_call(&id, &value["params"]),
            _ => self.mcp_error(&id, -32601, "Method not found."),
        }
    }

    fn on_mcp_call(&mut self, id: &Value, params: &Value) {
        if params["name"].as_str() != Some("fetch_page") {
            self.mcp_error(id, -32602, "Unknown tool.");
            return;
        }
        if self.headless.is_some() {
            self.mcp_error(id, -32000, "Another page is still loading.");
            return;
        }
        let Some(mut url) = params["arguments"]["url"].as_str().map(|text| text.trim().to_string()) else {
            self.mcp_error(id, -32602, "The url argument is missing.");
            return;
        };
        if url.is_empty() || url.len() > 2000 {
            self.mcp_error(id, -32602, "The url is not valid.");
            return;
        }
        if !url.starts_with("http://") && !url.starts_with("https://") {
            url = format!("https://{url}");
        }
        let tab = self.tabs.first().map(|tab| tab.id);
        self.headless = Some(Headless {
            json: false,
            mcp_id: Some(id.clone()),
            url: url.clone(),
            tab,
            started: Instant::now(),
            asked: false,
            tries: 0,
        });
        self.navigate_tab_input(0, &url);
    }

    /// The user picked where a website the assistant suggested should open: a normal tab or
    /// Silent Tern. The chat message keeps the answer and loses the buttons.
    fn on_assistant_open(&mut self, index: usize, mode: &str) {
        if self.silent.is_some() {
            return;
        }
        let Some(url) = self
            .assistant
            .messages
            .get(index)
            .and_then(|message| message.get("ask"))
            .and_then(|ask| ask.get("url"))
            .and_then(Value::as_str)
            .map(str::to_string)
        else {
            return;
        };
        let Some(url) = assistant::safe_site(&url, &url) else {
            return;
        };
        let host = url.split('/').nth(2).unwrap_or("").to_string();
        let opened = if mode == "tern" {
            self.new_tab(Some(&url));
            format!("Opened {host} in Tern")
        } else {
            self.open_silent(&url, false);
            format!("Opened {host} in Silent Tern")
        };
        if let Some(message) = self.assistant.messages.get_mut(index).and_then(Value::as_object_mut) {
            message.insert("note".into(), json!(opened));
            message.remove("ask");
        }
        self.assistant.dirty.set(true);
    }

    /// Fades the window to the theme colour with the Tern icon in the middle while it is dragged.
    fn drag_veil(&self, on: bool) {
        self.chrome_eval(&format!("window.tern && tern.veil({on});"));
        if let Some(view) = self.active_view() {
            // The page draws the same veil, so it must use the same colour as the chrome's.
            // Silent Tern has its own near-black; a mismatched page veil leaves dark bars at
            // the top and a lighter box around the icon.
            let veil = if self.silent.is_some() {
                "#161616"
            } else if self.dark {
                "#242424"
            } else {
                "#e6e6e6"
            };
            let js = format!(
                "window.__ternVeil && window.__ternVeil({on}, {}, {});",
                json_string(&self.icon_url),
                json_string(veil)
            );
            let _ = view.evaluate_script(&js);
        }
    }

    fn reset_overlays(&mut self) {
        self.leave_fullscreen();
        self.set_drawer(0.0);
        self.find_open = false;
        self.find_query.clear();
        self.find_status.clear();
    }

    fn focus_content(&self) {
        if let Some(view) = self.active_view() {
            let _ = view.focus();
        }
    }

    fn internal_title(url: &str) -> &'static str {
        match url {
            SETTINGS_URL => "Settings",
            HISTORY_URL => "History",
            BOOKMARKS_URL => "Bookmarks",
            PASSWORDS_URL => "Passwords",
            UPDATE_URL => "Update",
            MEMORY_URL => "Memory",
            DOWNLOADS_URL => "Downloads",
            SHORTCUTS_URL => "Shortcuts",
            PRIVACY_URL => "Privacy",
            TUTORIAL_URL => "Tutorial",
            _ => "Start",
        }
    }

    fn load_tab_url(&mut self, index: usize, url: &str) {
        let (url, place) = split_place(&self.allowed_url(url));
        let url = &url;
        let title = initial_title(url);
        let loading = !is_internal_url(url) && url != "about:blank";
        {
            let Some(tab) = self.tabs.get_mut(index) else {
                return;
            };
            tab.url = url.to_string();
            tab.place = place;
            tab.title = title;
            tab.loading = loading;
            tab.suspended = false;
            tab.favicon.clear();
        }
        let is_active = self.tabs.get(index).map(|tab| tab.id) == Some(self.active_id);
        if self.tabs[index].view.is_none() {
            if is_active {
                self.build_content_view(index);
            }
        } else {
            self.load_into_view(index);
        }
        if is_active {
            self.activate_views();
            self.update_window_title();
        }
        self.push_state();
    }

    fn navigate_tab_input(&mut self, index: usize, input: &str) {
        let url = resolve_url(input, &self.settings);
        self.load_tab_url(index, &url);
    }

    fn navigate_active(&mut self, input: &str) {
        if let Some(idx) = self.active_index() {
            self.navigate_tab_input(idx, input);
        }
    }

    fn new_tab(&mut self, input: Option<&str>) {
        let url = match input.map(str::trim).filter(|text| !text.is_empty()) {
            Some(text) => resolve_url(text, &self.settings),
            None => resolve_url(&self.settings.homepage, &self.settings),
        };
        self.insert_tab(self.tabs.len(), url);
    }

    fn insert_tab(&mut self, index: usize, url: String) {
        let url = self.allowed_url(&url);
        let title = initial_title(&split_place(&url).0);
        let id = self.next_id;
        self.next_id += 1;
        let index = index.clamp(self.pinned_count(), self.tabs.len());
        self.tabs.insert(index, Tab::new(id, url, title, false));
        // A new tab comes in from the right, the way the tab strip grows.
        self.switch_with_dir(id, Some(1.0));
    }

    /// Pinned tabs always come first.
    fn pinned_count(&self) -> usize {
        self.tabs.iter().filter(|tab| tab.pinned).count()
    }

    fn reopen_tab(&mut self) {
        let Some(closed) = self.closed_tabs.pop() else {
            self.toast("No closed tab to reopen");
            return;
        };
        let id = self.next_id;
        self.next_id += 1;
        let title = if closed.title.trim().is_empty() {
            initial_title(&closed.url)
        } else {
            closed.title
        };
        let pinned = self.pinned_count();
        let index = if closed.pinned {
            closed.index.min(pinned)
        } else {
            closed.index.clamp(pinned, self.tabs.len())
        };
        self.tabs.insert(index, Tab::new(id, closed.url, title, closed.pinned));
        self.switch_to(id);
    }

    fn close_tab(&mut self, id: Option<u64>) {
        self.stop_slide();
        let index = match id {
            Some(id) => self.index_of(id),
            None => self.active_index(),
        };
        let Some(index) = index else {
            return;
        };
        let closed = ClosedTab {
            url: self.tabs[index].url.clone(),
            title: self.tabs[index].title.clone(),
            pinned: self.tabs[index].pinned,
            index,
        };
        let was_active = self.tabs[index].id == self.active_id;
        if was_active {
            self.reset_overlays();
        }
        let had_right = index + 1 < self.tabs.len();
        let mut closed_tab = self.tabs.remove(index);
        let closed_id = closed_tab.id;
        self.features_on_close(&mut closed_tab);
        self.closed_tabs.push(closed);
        if self.closed_tabs.len() > 25 {
            self.closed_tabs.remove(0);
        }
        if self.tabs.is_empty() {
            let id = self.next_id;
            self.next_id += 1;
            self.tabs.push(Tab::new(id, START_URL.to_string(), initial_title(START_URL), false));
            self.active_id = id;
            self.activate_current();
        } else if was_active {
            let next_index = index.min(self.tabs.len() - 1);
            self.active_id = self.tabs[next_index].id;
            self.wake(next_index);
            // The closing page slides out over the page that takes over its place: to the right
            // when the right neighbour takes over, to the left for the last tab.
            if closed_tab.view.is_some() && self.tabs[next_index].view.is_some() {
                let mut dir = if had_right { -1.0 } else { 1.0 };
                // With the assistant panel open the page only ever leaves to the left, so it
                // never has to cross the panel.
                if self.assistant_width() > 0.0 && dir < 0.0 {
                    dir = 1.0;
                }
                let moved = {
                    let leaving = closed_tab.view.as_ref();
                    let next_view = self.tabs[next_index].view.as_ref();
                    if let (Some(leaving), Some(next_view)) = (leaving, next_view) {
                        let rect = self.content_rect();
                        let _ = next_view.set_bounds(rect);
                        let _ = next_view.set_memory_usage_level(MemoryUsageLevel::Normal);
                        view_events::show(next_view, true);
                        view_events::raise(leaving);
                        let _ = next_view.focus();
                        // Scrollbars stay out of the way while pages slide.
                        let _ = leaving.evaluate_script(SLIDE_BARS_HIDE);
                        let _ = next_view.evaluate_script(SLIDE_BARS_HIDE);
                        true
                    } else {
                        false
                    }
                };
                if moved {
                    *self.slide.borrow_mut() = Some(Slide {
                        old_id: closed_id,
                        new_id: self.active_id,
                        start: Instant::now(),
                        dir,
                        over: false,
                    });
                    self.tabs[next_index].last_active = Instant::now();
                    *self.leaving_tab.borrow_mut() = Some(closed_tab);
                    self.update_window_title();
                    self.push_state();
                    return;
                }
            }
            self.activate_current();
        } else {
            self.push_state();
        }
    }

    fn step_tab(&mut self, forward: bool) {
        if self.tabs.len() < 2 {
            return;
        }
        let Some(index) = self.active_index() else {
            return;
        };
        let next = if forward {
            (index + 1) % self.tabs.len()
        } else {
            (index + self.tabs.len() - 1) % self.tabs.len()
        };
        let id = self.tabs[next].id;
        self.switch_to(id);
    }

    fn reorder_tab(&mut self, id: u64, to_index: usize) {
        let Some(from) = self.index_of(id) else {
            return;
        };
        let tab = self.tabs.remove(from);
        let pinned = self.pinned_count();
        let to = if tab.pinned {
            to_index.min(pinned)
        } else {
            to_index.clamp(pinned, self.tabs.len())
        };
        self.tabs.insert(to, tab);
        self.push_state();
    }

    fn set_pinned(&mut self, id: u64, pinned: bool) {
        if let Some(idx) = self.index_of(id) {
            if self.tabs[idx].pinned != pinned {
                // Pinned tabs always run.
                self.wake(idx);
                let mut tab = self.tabs.remove(idx);
                tab.pinned = pinned;
                self.tabs.insert(self.pinned_count(), tab);
                self.push_state();
            }
        }
    }

    fn set_muted(&mut self, id: u64, muted: bool) {
        if let Some(idx) = self.index_of(id) {
            self.tabs[idx].muted = muted;
            if let Some(view) = &self.tabs[idx].view {
                view_events::set_muted(view, muted);
            }
            self.push_state();
        }
    }

    fn record_history(&mut self, url: &str, title: &str) {
        if !is_web_url(url) || self.silent.is_some() {
            return;
        }
        let now = config::unix_now();
        if let Some(first) = self.history.first_mut() {
            if first.url == url {
                if !title.trim().is_empty() && first.title != title {
                    first.title = title.to_string();
                    self.history_changed();
                }
                return;
            }
        }
        self.history.insert(
            0,
            HistoryEntry {
                url: url.to_string(),
                title: title.to_string(),
                time: now,
            },
        );
        if self.history.len() > 500 {
            self.history.truncate(500);
        }
        self.history_changed();
    }

    fn history_changed(&mut self) {
        self.history_dirty = true;
        self.library_changed();
    }

    fn bookmarks_changed(&mut self) {
        self.bookmarks_dirty = true;
        self.library_changed();
    }

    fn library_changed(&mut self) {
        self.library_dirty.set(true);
        self.pages_dirty.set(true);
        self.save_at.get_or_insert(Instant::now() + SAVE_DELAY);
    }

    fn toggle_bookmark_url(&mut self, url: &str, title: &str) {
        if self.silent.is_some() {
            self.toast("Silent Tern saves nothing, not even bookmarks");
            return;
        }
        if !is_web_url(url) {
            self.toast("Cannot bookmark this page");
            return;
        }
        if let Some(pos) = self.bookmarks.iter().position(|bm| bm.url == url) {
            self.bookmarks.remove(pos);
            self.bookmarks_changed();
            self.toast("Bookmark removed");
        } else {
            self.bookmarks.insert(
                0,
                Bookmark {
                    url: url.to_string(),
                    title: title.to_string(),
                },
            );
            if self.bookmarks.len() > 500 {
                self.bookmarks.truncate(500);
            }
            self.bookmarks_changed();
            self.toast("Bookmark added");
        }
        self.push_state();
    }

    fn toggle_bookmark_active(&mut self) {
        let Some(idx) = self.active_index() else {
            return;
        };
        let url = self.tabs[idx].url.clone();
        let title = self.tabs[idx].title.clone();
        self.toggle_bookmark_url(&url, &title);
    }

    /// Background tabs are refreshed when they are shown again, see `activate_current`.
    fn reload_active_page(&mut self) {
        if let Some(idx) = self.active_index() {
            if is_internal_url(&self.tabs[idx].url) && self.tabs[idx].view.is_some() {
                self.load_into_view(idx);
            }
        }
    }

    fn open_url_bar(&mut self, prefix: &str) {
        self.leave_fullscreen();
        if let Some(chrome) = &self.chrome {
            let _ = chrome.focus();
        }
        self.chrome_eval(&format!(
            "window.tern && tern.focusUrl({});",
            json_string(prefix)
        ));
    }

    fn open_find(&mut self) {
        self.leave_fullscreen();
        self.find_open = true;
        self.find_status.clear();
        self.apply_bounds();
        self.push_state();
        if let Some(chrome) = &self.chrome {
            let _ = chrome.focus();
        }
        self.chrome_eval("window.tern && tern.focusFind();");
        if !self.find_query.is_empty() {
            self.run_find(false);
        }
    }

    fn close_find(&mut self) {
        self.find_open = false;
        self.find_query.clear();
        self.find_status.clear();
        self.apply_bounds();
        self.push_state();
        self.focus_content();
    }

    fn run_find(&mut self, backwards: bool) {
        let query = self.find_query.clone();
        if query.is_empty() {
            self.find_status.clear();
            self.push_state();
            return;
        }
        let Some(view) = self.active_view() else {
            return;
        };
        let q = json_string(&query);
        let count_js = format!(
            "(function(){{ try {{ return (window.__ternFindCount ? window.__ternFindCount({q}) : 0); }} catch(e) {{ return 0; }} }})()"
        );
        let step_js = format!(
            "(function(){{ try {{ return !!(window.__ternFindStep && window.__ternFindStep({q}, {backwards})); }} catch(e) {{ return false; }} }})()",
            backwards = if backwards { "true" } else { "false" }
        );
        let active_id = self.active_id;
        let proxy = self.proxy.clone();
        let _ = view.evaluate_script_with_callback(&count_js, move |result| {
            let _ = proxy.send_event(UserEvent::FindResult { tab: active_id, result });
        });
        let _ = view.evaluate_script(&step_js);
    }

    fn update_find_query(&mut self, query: String) {
        self.find_query = query;
        if self.find_query.is_empty() {
            self.find_status.clear();
            self.push_state();
            return;
        }
        self.find_status = "…".to_string();
        self.push_state();
        self.run_find(false);
    }

    fn zoom_by(&mut self, delta: Option<f64>) {
        let Some(idx) = self.active_index() else {
            return;
        };
        let new_zoom = match delta {
            None => 1.0,
            Some(d) => (self.tabs[idx].zoom + d).clamp(0.3, 3.0),
        };
        let rounded = (new_zoom * 100.0).round() / 100.0;
        self.tabs[idx].zoom = rounded;
        if let Some(view) = &self.tabs[idx].view {
            let _ = view.zoom(rounded);
        }
        let pct = (rounded * 100.0).round() as i64;
        self.toast(&format!("Zoom {pct}%"));
        self.push_state();
    }

    fn copy_current_url(&mut self) {
        let Some(idx) = self.active_index() else {
            return;
        };
        let url = self.tabs[idx].url.clone();
        if copy_to_clipboard(&url) {
            self.toast("URL copied");
        } else {
            self.chrome_eval(&format!(
                "window.tern && tern.copyUrl({});",
                json_string(&url)
            ));
        }
    }

    fn reload_active(&mut self) {
        let Some(idx) = self.active_index() else {
            return;
        };
        if self.tabs[idx].view.is_none() {
            self.build_content_view(idx);
            self.activate_views();
            self.push_state();
            return;
        }
        self.reload_tab(self.active_id);
    }

    fn stop_active(&mut self) {
        let Some(idx) = self.active_index() else {
            return;
        };
        if let Some(view) = self.tabs[idx].view.as_ref() {
            view_events::stop(view);
        }
        if self.tabs[idx].loading {
            self.tabs[idx].loading = false;
            self.push_state();
        }
    }

    fn reload_tab(&mut self, id: u64) {
        let Some(idx) = self.index_of(id) else {
            return;
        };
        self.wake(idx);
        if is_internal_url(&self.tabs[idx].url) {
            self.load_into_view(idx);
        } else if let Some(view) = self.tabs[idx].view.as_ref() {
            let _ = view.reload();
        }
    }

    fn duplicate_tab(&mut self, id: u64) {
        let Some(idx) = self.index_of(id) else {
            return;
        };
        let new_id = self.next_id;
        self.next_id += 1;
        let source = &self.tabs[idx];
        let mut tab = Tab::new(new_id, source.url.clone(), source.title.clone(), false);
        tab.zoom = source.zoom;
        tab.favicon = source.favicon.clone();
        self.tabs.insert(idx + 1, tab);
        self.switch_to(new_id);
    }

    /// Closes every tab except `id` and pinned tabs.
    fn close_other_tabs(&mut self, id: u64) {
        if self.index_of(id).is_none() {
            return;
        }
        self.switch_to(id);
        let others: Vec<u64> = self
            .tabs
            .iter()
            .filter(|tab| tab.id != id && !tab.pinned)
            .map(|tab| tab.id)
            .collect();
        for other in others {
            self.close_tab(Some(other));
        }
    }

    fn show_tab_menu(&mut self, id: u64) {
        use native_menu::Entry;
        let Some(idx) = self.index_of(id) else {
            return;
        };
        let pinned = self.tabs[idx].pinned;
        let muted = self.tabs[idx].muted;
        let others = self.tabs.iter().any(|tab| tab.id != id && !tab.pinned);
        let entries = [
            Entry::Item(1, "Reload tab", true),
            Entry::Item(2, "Duplicate tab", true),
            Entry::Item(8, "Open in Silent Tern", self.silent.is_none() && is_web_url(&self.tabs[idx].url)),
            Entry::Item(3, if pinned { "Unpin tab" } else { "Pin tab" }, true),
            Entry::Item(4, if muted { "Unmute tab" } else { "Mute tab" }, true),
            Entry::Separator,
            Entry::Item(5, "Close tab", true),
            Entry::Item(6, "Close other tabs", others),
            Entry::Separator,
            Entry::Item(7, "Reopen closed tab", !self.closed_tabs.is_empty()),
        ];
        let Some(window) = self.window.as_ref() else {
            return;
        };
        let chosen = native_menu::popup(window, self.dark, &entries);
        self.focus_content();
        match chosen {
            Some(1) => self.reload_tab(id),
            Some(2) => self.duplicate_tab(id),
            Some(3) => self.set_pinned(id, !pinned),
            Some(4) => self.set_muted(id, !muted),
            Some(5) => self.close_tab(Some(id)),
            Some(6) => self.close_other_tabs(id),
            Some(7) => self.reopen_tab(),
            Some(8) => {
                if let Some(idx) = self.index_of(id) {
                    let url = self.tabs[idx].url.clone();
                    self.open_silent(&url, false);
                }
            }
            _ => {}
        }
    }

    /// Right click inside a page: a native menu for the tab's web view.
    fn show_page_menu(&mut self, id: u64) {
        use native_menu::Entry;
        let Some(idx) = self.index_of(id) else {
            return;
        };
        let (back, forward) = (self.tabs[idx].has_back(), self.tabs[idx].has_forward());
        let entries = [
            Entry::Item(1, "Back", back),
            Entry::Item(2, "Forward", forward),
            Entry::Item(3, "Reload", true),
            Entry::Separator,
            Entry::Item(4, "Inspect", self.tabs[idx].view.is_some()),
        ];
        let Some(window) = self.window.as_ref() else {
            return;
        };
        let chosen = native_menu::popup(window, self.dark, &entries);
        self.focus_content();
        if let Some(step @ (1 | 2)) = chosen {
            self.step_history(idx, step == 1);
            return;
        }
        let Some(view) = self.tabs[idx].view.as_ref() else {
            return;
        };
        match chosen {
            Some(3) => {
                let _ = view.reload();
            }
            Some(4) => view_events::open_devtools(view),
            _ => {}
        }
    }

    fn is_passwords_tab(&self, tab_id: Option<u64>) -> bool {
        tab_id
            .and_then(|id| self.index_of(id))
            .is_some_and(|idx| self.tabs[idx].url == PASSWORDS_URL)
    }

    fn is_update_tab(&self, tab_id: Option<u64>) -> bool {
        tab_id
            .and_then(|id| self.index_of(id))
            .is_some_and(|idx| self.tabs[idx].url == UPDATE_URL)
    }

    /// What the tern://update page shows: version, phase, the newer release and progress.
    fn update_json(&self) -> Value {
        let panel = &self.update;
        json!({
            "version": update::current(),
            "phase": panel.phase,
            "detail": panel.detail,
            "progress": panel.progress,
            "total": panel.total,
            "release": panel.release.as_ref().map(|release| json!({
                "version": release.version,
                "notes": release.notes,
                "size": release.size,
            })),
        })
    }

    /// Hands the current updater state to every open tern://update tab.
    fn push_update_ui(&self) {
        let state = self.update_json().to_string();
        let js = format!("window.ternUpdate && ternUpdate({state});");
        for tab in &self.tabs {
            if tab.url == UPDATE_URL {
                if let Some(view) = &tab.view {
                    let _ = view.evaluate_script(&js);
                }
            }
        }
    }

    /// Asks GitHub for the newest release. `auto` is the quiet check Tern does by itself.
    fn start_update_check(&mut self, auto: bool) {
        if matches!(self.update.phase, "checking" | "downloading") {
            return;
        }
        self.update.phase = "checking";
        self.update.detail.clear();
        self.update_auto = auto;
        if !auto {
            self.push_update_ui();
        }
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let _ = proxy.send_event(UserEvent::UpdateChecked(update::check()));
        });
    }

    fn on_update_checked(&mut self, result: Result<Option<update::Release>, String>) {
        let auto = std::mem::take(&mut self.update_auto);
        match result {
            Ok(Some(release)) => {
                let version = release.version.clone();
                self.update.release = Some(release);
                self.update.phase = "available";
                self.update.detail.clear();
                if auto {
                    self.toast(&format!("Tern {version} is available - open tern://update"));
                }
            }
            Ok(None) => {
                self.update.release = None;
                self.update.phase = "latest";
                self.update.detail.clear();
            }
            Err(err) => {
                // A quiet check that fails stays quiet.
                if !auto {
                    self.update.phase = "error";
                    self.update.detail = err;
                }
            }
        }
        self.push_update_ui();
    }

    fn start_update_download(&mut self) {
        if self.update.phase != "available" {
            return;
        }
        let Some(release) = self.update.release.clone() else {
            return;
        };
        self.update.phase = "downloading";
        self.update.progress = 0;
        self.update.total = release.size;
        self.push_update_ui();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let dest = std::env::temp_dir().join(format!("tern-update-{}.exe", release.version));
            let _ = std::fs::remove_file(&dest);
            let result = update::download(&release, &dest, &|done, total| {
                let _ = proxy.send_event(UserEvent::UpdateProgress(done, total));
            });
            let _ = proxy.send_event(UserEvent::UpdateDownloaded(result.map(|()| dest)));
        });
    }

    /// The update is on disk: start the little helper inside it and end this Tern. The helper
    /// waits for this process, swaps the exe and starts the new version by itself.
    fn on_update_downloaded(&mut self, result: Result<PathBuf, String>, event_loop: &ActiveEventLoop) {
        match result {
            Ok(file) => {
                let current = std::env::current_exe().unwrap_or_default();
                let started = Command::new(&file)
                    .arg("--apply-update")
                    .arg(&current)
                    .arg(std::process::id().to_string())
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .is_ok();
                if started {
                    self.update.phase = "ready";
                    self.update.detail.clear();
                    self.push_update_ui();
                    self.quit(event_loop);
                } else {
                    self.update.phase = "error";
                    self.update.detail = "The update was downloaded but could not be started.".into();
                    self.push_update_ui();
                }
            }
            Err(err) => {
                self.update.phase = "error";
                self.update.detail = err;
                self.push_update_ui();
            }
        }
    }

    /// Shows the vault page again after it changed.
    fn refresh_passwords_page(&mut self) {
        self.pages_dirty.set(true);
        if self.active_index().is_some_and(|idx| self.tabs[idx].url == PASSWORDS_URL) {
            self.reload_active_page();
        }
    }

    fn handle_passwords(&mut self, kind: &str, value: &Value) {
        let field = |name: &str| value.get(name).and_then(Value::as_str).unwrap_or("");
        let mut changed = true;
        match kind {
            "password_create" => match passwords::Passwords::create(&self.config_dir, field("password")) {
                Ok(vault) => {
                    self.passwords = vault;
                    self.toast("Password vault created");
                }
                Err(err) => {
                    self.toast(&err);
                    changed = false;
                }
            },
            "password_unlock" => match passwords::Passwords::unlock(&self.config_dir, field("password")) {
                Ok(vault) => {
                    self.passwords = vault;
                    self.toast("Vault unlocked");
                    self.fill_logins();
                }
                Err(err) => {
                    self.toast(&err);
                    changed = false;
                }
            },
            "password_lock" => {
                self.passwords = passwords::Passwords::default();
                self.toast("Vault locked");
            }
            "password_add" => {
                if !self.passwords.unlocked() {
                    self.toast("Unlock the vault first");
                    changed = false;
                } else {
                    let result = self.passwords.add(
                        &self.config_dir,
                        field("site"),
                        field("username"),
                        field("password"),
                    );
                    match result {
                        Ok(()) => self.toast("Login saved"),
                        Err(err) => {
                            self.toast(&err);
                            changed = false;
                        }
                    }
                }
            }
            "password_delete" => {
                if !self.passwords.unlocked() {
                    return;
                }
                let index = value.get("index").and_then(Value::as_u64).map_or(usize::MAX, |n| n as usize);
                match self.passwords.remove(&self.config_dir, index) {
                    Ok(()) => self.toast("Login deleted"),
                    Err(err) => {
                        self.toast(&err);
                        changed = false;
                    }
                }
            }
            "password_reset" => {
                // Forgot the master password: the only way on is a new, empty vault.
                match passwords::reset(&self.config_dir) {
                    Ok(()) => {
                        self.passwords = passwords::Passwords::default();
                        self.toast("Vault deleted - all saved passwords are gone");
                    }
                    Err(err) => {
                        self.toast(&err);
                        changed = false;
                    }
                }
            }
            _ => return,
        }
        if changed {
            self.refresh_passwords_page();
        }
        self.push_state();
    }

    /// A login form was sent with a password: remember it while the vault is unlocked.
    fn on_login_submit(&mut self, tab_id: u64, value: &Value) {
        if self.silent.is_some() || !self.passwords.unlocked() {
            if self.silent.is_none() && passwords::exists(&self.config_dir) {
                self.toast("Unlock Tern Passwords to save this login");
            }
            return;
        }
        let Some(idx) = self.index_of(tab_id) else {
            return;
        };
        // Only the site shown in the tab may save a login, never a frame inside it.
        let host = passwords::host_of(&self.tabs[idx].url);
        let site = passwords::site_of(value.get("site").and_then(Value::as_str).unwrap_or(""));
        if host.is_empty() || site != host {
            return;
        }
        let username = value.get("username").and_then(Value::as_str).unwrap_or("").chars().take(200).collect::<String>();
        let password = value.get("password").and_then(Value::as_str).unwrap_or("").chars().take(500).collect::<String>();
        match self.passwords.remember(&self.config_dir, &host, &username, &password) {
            Ok(true) => {
                self.toast(&format!("Login saved for {host}"));
                self.refresh_passwords_page();
                self.push_state();
            }
            Ok(false) => {}
            Err(err) => self.toast(&err),
        }
    }

    /// Fills the saved login into every open tab of that site (once the vault is unlocked).
    fn fill_logins(&self) {
        if self.silent.is_some() {
            return;
        }
        for tab in &self.tabs {
            self.fill_login(tab);
        }
    }

    fn fill_login(&self, tab: &Tab) {
        let Some(view) = tab.view.as_ref() else {
            return;
        };
        if self.silent.is_some() || is_internal_url(&tab.url) || !is_web_url(&tab.url) {
            return;
        }
        let host = passwords::host_of(&tab.url);
        let Some(entry) = self.passwords.find(&host) else {
            return;
        };
        let js = format!(
            "window.__ternFillLogin && window.__ternFillLogin({}, {});",
            json_string(&entry.username),
            json_string(&entry.password)
        );
        let _ = view.evaluate_script(&js);
    }

    /// Goes one page back or forward in a tab.
    fn step_history(&mut self, idx: usize, back: bool) {
        let tab = &self.tabs[idx];
        let Some(view) = tab.view.as_ref() else {
            return;
        };
        if tab.trail.is_empty() {
            let result = if back { view.go_back() } else { view.go_forward() };
            if let Err(err) = result {
                eprintln!("tern: history step error: {err}");
            }
            return;
        }
        // The tab was unloaded before. Whether the view itself or the trail knows the next page
        // depends on what is in the view's own list.
        self.ask_history(idx, Some(back));
    }

    fn ask_history(&self, idx: usize, step: Option<bool>) {
        let tab = self.tabs[idx].id;
        let proxy = self.proxy.clone();
        if let Some(view) = self.tabs[idx].view.as_ref() {
            view_events::navigation_history(view, move |answer| {
                let _ = proxy.send_event(UserEvent::TabHistory { tab, step, answer });
            });
        }
    }

    fn on_tab_history(&mut self, id: u64, step: Option<bool>, answer: &str) {
        let Some(idx) = self.index_of(id) else {
            return;
        };
        let known = trail::neighbours(answer);
        let Some(back) = step else {
            // The user may have come back in the meantime.
            if !matches!(self.next_rest(&self.tabs[idx]), Some((_, Rest::Unload))) {
                return;
            }
            let tab = &mut self.tabs[idx];
            match known {
                Some((before, after)) => tab.trail.absorb(before, after),
                // Better a sleeping tab than one that forgot where it came from.
                None if tab.can_back || tab.can_forward => return,
                None => {}
            }
            self.unload_tab(idx);
            return;
        };
        let (before, after) = known.unwrap_or_default();
        let native = if back { !before.is_empty() } else { !after.is_empty() };
        let tab = &mut self.tabs[idx];
        if native {
            if let Some(view) = tab.view.as_ref() {
                let _ = if back { view.go_back() } else { view.go_forward() };
            }
            return;
        }
        let current = tab.url.clone();
        tab.trail.absorb(before, after);
        let Some(url) = tab.trail.step(back, &current) else {
            return;
        };
        // A new view starts with an empty list of its own, so the trail stays correct. The old
        // one goes away after the new one is on the screen.
        let mut old = Tab::new(id, String::new(), String::new(), false);
        old.view = tab.view.take();
        tab.can_back = false;
        tab.can_forward = false;
        tab.scroll = None;
        self.load_tab_url(idx, &url);
        self.finish_in_background(&mut old);
        drop(old);
    }

    fn handle_action(&mut self, action: &str, event_loop: &ActiveEventLoop) {
        match action {
            "new_tab" => self.new_tab(None),
            "close_tab" => self.close_tab(None),
            "reopen_tab" => self.reopen_tab(),
            "focus_url" => self.open_url_bar(""),
            "reload" => self.reload_active(),
            "stop" => self.stop_active(),
            "copy_url" => self.copy_current_url(),
            "back" | "forward" => {
                if let Some(idx) = self.active_index() {
                    self.step_history(idx, action == "back");
                }
            }
            "next_tab" => self.step_tab(true),
            "prev_tab" => self.step_tab(false),
            "find" => self.open_find(),
            "zoom_in" => self.zoom_by(Some(0.1)),
            "zoom_out" => self.zoom_by(Some(-0.1)),
            "zoom_reset" => self.zoom_by(None),
            "toggle_bookmark" => self.toggle_bookmark_active(),
            "fullscreen" => {
                self.user_fullscreen = !self.is_fullscreen();
                if !self.user_fullscreen && self.page_fullscreen {
                    self.page_fullscreen = false;
                    if let Some(view) = self.active_view() {
                        let _ = view.evaluate_script("document.exitFullscreen()");
                    }
                }
                self.update_fullscreen();
            }
            "home" => {
                let home = self.settings.homepage.clone();
                self.navigate_active(&home);
            }
            "silent" => self.open_silent("", false),
            "assistant" => self.toggle_assistant(),
            "downloads" => self.open_page(DOWNLOADS_URL),
            "add_shortcut" => self.add_shortcut(),
            "devtools" => self.open_devtools(),
            "quit" => self.ask_quit(event_loop),
            _ => {}
        }
    }

    fn handle_address_submit(&mut self, text: &str, _event_loop: &ActiveEventLoop) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        self.set_drawer(0.0);
        self.focus_content();
        self.navigate_active(trimmed);
    }

    /// The tutorial is not part of it: its setting decides at every start.
    fn session(&self) -> SessionFile {
        let tabs: Vec<&Tab> = self.tabs.iter().filter(|tab| tab.url != TUTORIAL_URL).collect();
        SessionFile {
            active: tabs.iter().position(|tab| tab.id == self.active_id).unwrap_or(0),
            tabs: tabs
                .into_iter()
                .map(|tab| SessionTab {
                    url: tab.url.clone(),
                    title: tab.title.clone(),
                    pinned: tab.pinned,
                })
                .collect(),
        }
    }

    /// Writes whatever changed since the last call.
    fn save_all(&mut self) {
        self.save_at = None;
        if self.silent.is_some() {
            return;
        }
        // In case Tern does not end normally.
        if self.cookies_at.is_none_or(|at| at.elapsed() > Duration::from_secs(60)) {
            self.cookies_at = Some(Instant::now());
            self.keep_cookies(false);
        }
        if std::mem::take(&mut self.history_dirty) {
            config::save_history(&self.config_dir, &self.history);
        }
        if std::mem::take(&mut self.more.stats_dirty) {
            if let Err(err) = self.more.stats.store(&self.config_dir) {
                eprintln!("tern: {err}");
            }
        }
        if std::mem::take(&mut self.bookmarks_dirty) {
            config::save_bookmarks(&self.config_dir, &self.bookmarks);
        }
        let session = self.session();
        let text = serde_json::to_string(&session).unwrap_or_default();
        if text != self.saved_session {
            config::save_session(&self.config_dir, &session);
            self.saved_session = text;
        }
    }

    fn handle_settings_save(&mut self, value: &Value) {
        let mut new_settings: Settings = match serde_json::from_value(value.clone()) {
            Ok(settings) => settings,
            Err(err) => {
                eprintln!("tern: settings parse error: {err}");
                self.toast("Could not save settings");
                return;
            }
        };
        // The assistant panel owns these two, not the settings page.
        new_settings.assistant_page_access = self.settings.assistant_page_access;
        new_settings.assistant_asked = self.settings.assistant_asked;
        // Changed by its own button, see features.rs.
        new_settings.download_dir = self.settings.download_dir.clone();
        // Picked on the live Themes card, not in the saved form.
        new_settings.custom_theme = self.settings.custom_theme.clone();
        new_settings.sanitize();
        let old_dark = self.dark;
        let old = self.settings.clone();
        self.settings = new_settings;
        config::save_settings(&self.config_dir, &self.settings);
        self.theme = if self.silent.is_none() { themes::load(&self.settings.custom_theme) } else { None };
        self.dark = self.resolve_dark();

        let keymap_json = serde_json::to_string(&self.settings.keybindings)
            .unwrap_or_else(|_| "{}".to_string());
        let block = if self.settings.block_trackers {
            "true"
        } else {
            "false"
        };
        self.update_keymap();
        self.pages_dirty.set(true);
        let bars = if self.settings.show_scrollbars { "true" } else { "false" };
        let captcha = if self.settings.captcha_helper { "true" } else { "false" };
        let update_js = format!(
            "window.__ternSetKeymap && window.__ternSetKeymap({keymap_json}); window.__ternSetBlocking && window.__ternSetBlocking({block}); window.__ternBars && window.__ternBars({bars}); window.__ternCaptcha = {captcha};"
        );
        for tab in &self.tabs {
            if let Some(view) = &tab.view {
                let _ = view.evaluate_script(&update_js);
            }
        }

        let theme_changed = old_dark != self.dark;
        let layout_changed = old.ui_scale != self.settings.ui_scale
            || old.compact_mode != self.settings.compact_mode
            || old.font_family != self.settings.font_family;
        if theme_changed {
            self.apply_theme();
        }
        if theme_changed || layout_changed {
            self.reload_active_page();
        }
        self.apply_bounds();
        self.push_state();
        self.toast("Settings saved");
    }

    /// Websites follow the browser theme through prefers-color-scheme.
    fn apply_theme(&self) {
        let tabs = self.tabs.iter().filter_map(|tab| Some((tab.view.as_ref()?, tab.url.as_str())));
        for (view, url) in tabs.chain(self.chrome.as_ref().map(|chrome| (chrome, START_URL))) {
            let _ = view.set_theme(wry_theme(self.dark));
            let _ = view.set_background_color(self.page_bg_color(url));
        }
    }

    fn clear_data(&mut self, target: &str) {
        match target {
            "history" => {
                self.history.clear();
                self.history_changed();
                // The names of visited websites are history too.
                self.more.stats.sites.clear();
                self.more.stats_dirty = true;
                if self.active_index().is_some_and(|idx| self.tabs[idx].url == HISTORY_URL) {
                    self.reload_active_page();
                }
                self.toast("History cleared");
            }
            "cache" | "cookies" => {
                let result = if let Some(chrome) = &self.chrome {
                    chrome.clear_all_browsing_data()
                } else if let Some(view) = self.active_view() {
                    view.clear_all_browsing_data()
                } else {
                    Ok(())
                };
                match result {
                    Ok(()) => self.toast("Cache and cookies cleared"),
                    Err(err) => {
                        eprintln!("tern: clear browsing data error: {err}");
                        self.toast("Could not clear browsing data");
                    }
                }
            }
            _ => {}
        }
    }

    /// When the next background tab is due to be unloaded.
    fn next_tab_step(&self) -> Option<Instant> {
        self.tabs.iter().filter_map(|tab| self.next_rest(tab)).map(|(at, _)| at).min()
    }

    /// When a background tab is due for its next step, and which one. Pinned tabs and tabs with
    /// sound have none.
    fn next_rest(&self, tab: &Tab) -> Option<(Instant, Rest)> {
        let resting = tab.id != self.active_id
            && tab.view.is_some()
            && tab.prepared
            && !tab.waiting
            && !tab.pinned
            && self.more.hub.borrow().active_in(tab.id) == 0
            && !self.more.has_prompt(tab.id)
            && !(self.settings.keep_audio_tabs && tab.audible);
        if !resting {
            return None;
        }
        rest_step(self.settings.sleep_timeout_secs, self.settings.suspend_timeout_secs, tab)
    }

    /// Lets background tabs rest in two stages. First they sleep: hidden and frozen, with
    /// everything in them kept. Later their page is closed and loads again when it is needed,
    /// unless it said that something in it is unsaved or the engine calls it busy.
    fn tend_tabs(&mut self) {
        let now = Instant::now();
        for idx in 0..self.tabs.len() {
            let Some((at, step)) = self.next_rest(&self.tabs[idx]) else { continue };
            if at > now {
                continue;
            }
            self.tabs[idx].retry_at = Some(now + TAB_RETRY);
            match step {
                Rest::Check => {
                    let (tab, proxy) = (self.tabs[idx].id, self.proxy.clone());
                    if let Some(view) = self.tabs[idx].view.as_ref() {
                        let _ = view.evaluate_script_with_callback(TAB_CHECK_JS, move |answer| {
                            let _ = proxy.send_event(UserEvent::TabCheck { tab, answer });
                        });
                    }
                }
                Rest::Sleep => self.put_to_sleep(idx),
                Rest::Unload => self.ask_history(idx, None),
            }
        }
    }

    fn on_tab_check(&mut self, id: u64, answer: &str) {
        let Some(idx) = self.index_of(id) else {
            return;
        };
        // The user may have come back in the meantime.
        if !matches!(self.next_rest(&self.tabs[idx]), Some((_, Rest::Check))) {
            return;
        }
        let answer: Value = serde_json::from_str(answer).unwrap_or(Value::Null);
        let tab = &mut self.tabs[idx];
        tab.keep = answer["keep"].as_bool().unwrap_or(true);
        let place = |name: &str| answer[name].as_f64().unwrap_or(0.0).max(0.0);
        let (x, y) = (place("x"), place("y"));
        tab.scroll = (x + y > 0.0).then(|| (tab.url.clone(), x, y));
        self.put_to_sleep(idx);
    }

    fn put_to_sleep(&mut self, idx: usize) {
        let tab = &mut self.tabs[idx];
        let Some(view) = tab.view.as_ref() else {
            return;
        };
        tab.asleep = true;
        let (id, proxy) = (tab.id, self.proxy.clone());
        let _ = view.set_memory_usage_level(MemoryUsageLevel::Low);
        view_events::sleep(view, move |agreed| {
            let _ = proxy.send_event(UserEvent::TabSlept { tab: id, agreed });
        });
        self.push_state();
    }

    fn on_tab_slept(&mut self, id: u64, agreed: bool) {
        // Every Silent Tern page has the tools attached that set its time zone, which can make the
        // engine refuse. A tab with sound only gets here if the settings do not protect it.
        let silent = self.silent.is_some();
        if let Some(tab) = self.index_of(id).map(|idx| &mut self.tabs[idx]).filter(|tab| tab.asleep) {
            tab.frozen = agreed || silent || tab.audible;
            if tab.frozen {
                tab.retry_at = None;
            }
        }
    }

    /// Lets a sleeping page run again. Does nothing for other tabs.
    fn wake(&mut self, idx: usize) {
        let tab = &mut self.tabs[idx];
        tab.retry_at = None;
        if !tab.asleep {
            return;
        }
        tab.asleep = false;
        tab.frozen = false;
        tab.keep = false;
        tab.scroll = None;
        tab.last_active = Instant::now();
        if let Some(view) = &tab.view {
            view_events::enable_controller(view);
        }
        self.push_state();
    }

    /// Closes the page of a tab. Dropping the view closes its controller, and the engine ends
    /// the page's process when no other tab uses it.
    fn unload_tab(&mut self, idx: usize) {
        let tab = &mut self.tabs[idx];
        tab.view = None;
        tab.suspended = true;
        tab.asleep = false;
        tab.frozen = false;
        tab.retry_at = None;
        tab.loading = false;
        tab.audible = false;
        tab.can_back = false;
        tab.can_forward = false;
        self.push_state();
    }

    /// A minimized window draws nothing: the chrome and the page are told that nobody sees them,
    /// like in any other browser. Pages with sound and pinned tabs carry on.
    fn park(&mut self, on: bool) {
        if self.parked == on {
            return;
        }
        self.parked = on;
        self.stop_slide();
        let page = self
            .active_index()
            .map(|idx| &self.tabs[idx])
            .filter(|tab| !on || !(tab.audible || tab.pinned))
            .and_then(|tab| tab.view.as_ref());
        for view in self.chrome.iter().chain(page) {
            if on {
                view_events::hide_controller(view);
                let _ = view.set_memory_usage_level(MemoryUsageLevel::Low);
            } else {
                let _ = view.set_memory_usage_level(MemoryUsageLevel::Normal);
                view_events::enable_controller(view);
            }
        }
    }

    /// Measures all processes for the tern://memory page that asked.
    fn collect_memory(&self, tab: u64) {
        let asked = self.index_of(tab).is_some_and(|idx| self.tabs[idx].url == MEMORY_URL);
        let Some(chrome) = self.chrome.as_ref().filter(|_| asked) else {
            return;
        };
        let proxy = self.proxy.clone();
        let done = move |engine| {
            let _ = proxy.send_event(UserEvent::Memory { tab, engine });
        };
        if view_events::processes(chrome, done).is_err() {
            // An old WebView2 Runtime. The processes are still measured, only without their role.
            let _ = self.proxy.send_event(UserEvent::Memory { tab, engine: Vec::new() });
        }
    }

    fn on_memory(&self, id: u64, engine: &[memory::EngineProcess]) {
        let Some(idx) = self.index_of(id).filter(|idx| self.tabs[*idx].url == MEMORY_URL) else {
            return;
        };
        let mut data = memory::report(engine, |process| {
            let mut names: Vec<String> = Vec::new();
            for page in &process.pages {
                let url = from_webview_url(page);
                let tab = self.tabs.iter().find(|tab| tab.view.is_some() && tab.url == url);
                let name = match tab {
                    Some(tab) => tab.title.clone(),
                    // The chrome is loaded from memory and has no address.
                    None if url.is_empty() || url.starts_with("about:") || url.starts_with("data:") => continue,
                    None => format!("frame of {}", url.split('/').nth(2).unwrap_or("a page")),
                };
                if !names.contains(&name) {
                    names.push(name);
                }
            }
            if names.is_empty() && !process.pages.is_empty() {
                names.push("Tern window (tabs, toolbar, assistant panel)".into());
            }
            names.join(", ")
        });
        let tabs: Vec<Value> = self
            .tabs
            .iter()
            .map(|tab| {
                let state = match tab {
                    _ if tab.id == self.active_id => "Active",
                    _ if tab.view.is_none() => "Unloaded",
                    _ if tab.asleep && tab.frozen && tab.keep => "Asleep, never unloaded: has unsaved input",
                    _ if tab.asleep && tab.frozen => "Asleep",
                    _ if tab.asleep => "Hidden, the engine says it is busy",
                    _ if tab.pinned => "Running (pinned)",
                    _ if self.more.hub.borrow().active_in(tab.id) > 0 => "Running (download)",
                    _ if tab.audible => "Running (sound)",
                    _ => "Running in the background",
                };
                json!({ "title": tab.title, "state": state })
            })
            .collect();
        data["tabs"] = json!(tabs);
        if let Some(view) = &self.tabs[idx].view {
            let _ = view.evaluate_script(&format!("window.ternMemory && ternMemory({data});"));
        }
    }

    fn handle_ipc(
        &mut self,
        tab_id: Option<u64>,
        trusted: bool,
        message: &str,
        event_loop: &ActiveEventLoop,
    ) {
        let Ok(value) = serde_json::from_str::<Value>(message) else {
            return;
        };
        let kind = value.get("type").and_then(Value::as_str).unwrap_or("");
        // Any website can send messages. It may only do what a key press or a click in the page can do.
        if !trusted && !matches!(kind, "action" | "copied" | "page_menu" | "login_submit" | "blocked") {
            return;
        }
        if self.silent.is_some()
            && matches!(
                kind,
                "settings_save"
                    | "clear"
                    | "assistant"
                    | "assistant_install"
                    | "assistant_clear"
                    | "assistant_consent"
                    | "assistant_page_access"
                    | "password_create"
                    | "password_unlock"
                    | "password_lock"
                    | "password_add"
                    | "password_delete"
                    | "password_reset"
                    | "update_check"
                    | "update_download"
            )
        {
            self.toast("Not available in Silent Tern");
            return;
        }
        match kind {
            "copied" => self.toast("Copied"),
            "blocked" => {
                if let Some(id) = tab_id {
                    self.on_blocked(id, value.get("host").and_then(Value::as_str).unwrap_or(""));
                }
            }
            "page_menu" => {
                if let Some(id) = tab_id {
                    self.show_page_menu(id);
                }
            }
            "login_submit" => {
                if let Some(id) = tab_id {
                    self.on_login_submit(id, &value);
                }
            }
            "password_create" | "password_unlock" | "password_lock" | "password_add" | "password_delete"
            | "password_reset" => {
                if trusted && self.is_passwords_tab(tab_id) {
                    self.handle_passwords(kind, &value);
                }
            }
            "update_check" => {
                if trusted && self.is_update_tab(tab_id) {
                    self.start_update_check(false);
                }
            }
            "update_download" => {
                if trusted && self.is_update_tab(tab_id) {
                    self.start_update_download();
                }
            }
            "assistant_open" => {
                if trusted && tab_id.is_none() {
                    let index = value.get("index").and_then(Value::as_u64).map_or(usize::MAX, |n| n as usize);
                    let mode = value.get("mode").and_then(Value::as_str).unwrap_or("silent");
                    self.on_assistant_open(index, mode);
                }
            }
            "assistant_consent" => {
                if trusted && tab_id.is_none() {
                    let allow = value.get("allow").and_then(Value::as_bool).unwrap_or(false);
                    self.on_assistant_consent(allow);
                }
            }
            "assistant_page_access" => {
                if trusted && tab_id.is_none() {
                    let on = value.get("on").and_then(Value::as_bool).unwrap_or(false);
                    self.set_assistant_page_access(on);
                }
            }
            "assistant" => {
                if let Some(text) = value.get("text").and_then(Value::as_str).filter(|_| tab_id.is_none()) {
                    self.ask_assistant(assistant::Request::Ask {
                        question: text.chars().take(1000).collect(),
                        page: None,
                    });
                }
            }
            "assistant_install" if tab_id.is_none() => self.ask_assistant(assistant::Request::Install),
            "assistant_clear" if tab_id.is_none() => self.ask_assistant(assistant::Request::Clear),
            "ready" => {
                self.chrome_ready = true;
                self.last_state.borrow_mut().clear();
                self.library_dirty.set(true);
                self.assistant.dirty.set(true);
                self.push_state();
                self.flush_ui();
                self.show_window();
            }
            "action" => {
                if let Some(action) = value.get("action").and_then(Value::as_str) {
                    self.handle_action(action, event_loop);
                }
            }
            "navigate" => {
                if let Some(input) = value.get("url").and_then(Value::as_str) {
                    let index = tab_id
                        .and_then(|id| self.index_of(id))
                        .or_else(|| self.active_index());
                    if let Some(index) = index {
                        self.navigate_tab_input(index, input);
                    }
                }
            }
            "address_submit" => {
                if let Some(text) = value.get("text").and_then(Value::as_str) {
                    self.handle_address_submit(text, event_loop);
                }
            }
            // The page always gets the focus here, never the chrome. Answering a focus change of
            // the address field with another focus change makes both sides fight for it forever.
            "focus_content" => {
                self.set_drawer(0.0);
                self.focus_content();
            }
            // After a click on the toolbar, unless a text field is in use.
            "idle_focus" => {
                if self.drawer_px == 0.0 && !self.find_open {
                    self.focus_content();
                }
            }
            "drawer" => self.set_drawer(value.get("px").and_then(Value::as_f64).unwrap_or(0.0)),
            "memory_refresh" => {
                if let Some(id) = tab_id {
                    self.collect_memory(id);
                }
            }
            "tab_menu" => {
                if let Some(id) = value.get("id").and_then(Value::as_u64) {
                    self.show_tab_menu(id);
                }
            }
            "new_tab" => {
                let url = value.get("url").and_then(Value::as_str);
                self.new_tab(url);
            }
            "close_tab" => {
                let id = value
                    .get("id")
                    .and_then(Value::as_u64)
                    .or(tab_id);
                self.close_tab(id);
            }
            "select_tab" => {
                if let Some(id) = value.get("id").and_then(Value::as_u64) {
                    self.switch_to(id);
                }
            }
            "reorder_tab" => {
                if let (Some(id), Some(to)) = (
                    value.get("id").and_then(Value::as_u64),
                    value.get("to").and_then(Value::as_u64),
                ) {
                    self.reorder_tab(id, to as usize);
                }
            }
            "pin_tab" => {
                if let Some(id) = value.get("id").and_then(Value::as_u64) {
                    let pinned = value.get("pinned").and_then(Value::as_bool).unwrap_or(false);
                    self.set_pinned(id, pinned);
                }
            }
            "mute_tab" => {
                if let Some(id) = value.get("id").and_then(Value::as_u64) {
                    let muted = value.get("muted").and_then(Value::as_bool).unwrap_or(false);
                    self.set_muted(id, muted);
                }
            }
            "toggle_bookmark" => {
                let index = tab_id
                    .and_then(|id| self.index_of(id))
                    .or_else(|| self.active_index());
                if let Some(index) = index {
                    let url = self.tabs[index].url.clone();
                    let title = self.tabs[index].title.clone();
                    self.toggle_bookmark_url(&url, &title);
                }
            }
            "toggle_bookmark_url" => {
                if let Some(url) = value.get("url").and_then(Value::as_str) {
                    let title = self
                        .bookmarks
                        .iter()
                        .find(|bm| bm.url == url)
                        .map(|bm| bm.title.clone())
                        .or_else(|| {
                            self.history
                                .iter()
                                .find(|entry| entry.url == url)
                                .map(|entry| entry.title.clone())
                        })
                        .unwrap_or_else(|| url.to_string());
                    self.toggle_bookmark_url(url, &title);
                }
            }
            "find_open" => self.open_find(),
            "find_close" => self.close_find(),
            "find_query" => {
                let text = value
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                self.update_find_query(text);
            }
            "find_step" => {
                let backwards = value
                    .get("backwards")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                self.run_find(backwards);
            }
            "window" => {
                let win_action = value.get("action").and_then(Value::as_str).unwrap_or("");
                match win_action {
                    "drag" => {
                        // Tern follows the cursor itself until the button is released. A late
                        // request after a lag finds the button already up and does nothing.
                        // The veil stays on for the whole drag.
                        if window_frame::mouse_down() {
                            if let Some(window) = &self.window {
                                self.drag_veil(true);
                                window_frame::drag_window(window);
                                self.drag_veil(false);
                            }
                        }
                    }
                    "resize" => {
                        if let Some(window) = &self.window {
                            let edge = value.get("edge").and_then(Value::as_str).unwrap_or("n");
                            window_frame::resize_window(window, edge);
                        }
                    }
                    "minimize" => {
                        if let Some(window) = &self.window {
                            window.set_minimized(true);
                        }
                    }
                    "toggle_maximize" => {
                        if let Some(window) = &self.window {
                            let next = !window.is_maximized();
                            window.set_maximized(next);
                        }
                    }
                    "close" => self.ask_quit(event_loop),
                    _ => {}
                }
            }
            "settings_save" => {
                if let Some(settings) = value.get("settings") {
                    self.handle_settings_save(settings);
                }
            }
            "clear" => {
                let target = value.get("target").and_then(Value::as_str).unwrap_or("");
                self.clear_data(target);
            }
            _ => self.handle_feature(kind, tab_id, &value),
        }
    }

    fn on_title(&mut self, tab_id: u64, title: String) {
        if title.trim().is_empty() {
            return;
        }
        let Some(idx) = self.index_of(tab_id) else {
            return;
        };
        if self.tabs[idx].title == title {
            return;
        }
        self.tabs[idx].title = title.clone();
        let url = self.tabs[idx].url.clone();
        if is_web_url(&url) {
            if let Some(entry) = self.history.iter_mut().find(|entry| entry.url == url) {
                if entry.title != title {
                    entry.title = title.clone();
                    self.history_changed();
                }
            }
        }
        if tab_id == self.active_id {
            self.update_window_title();
        }
        self.push_state();
    }

    fn on_view_event(&mut self, id: u64, event: ViewEvent, event_loop: &ActiveEventLoop) {
        // These also matter after the tab was closed.
        let event = match event {
            ViewEvent::Download(notice) => return self.on_download(id, notice),
            ViewEvent::Permission { request, origin, kind } => return self.on_permission(id, request, origin, kind),
            ViewEvent::NewWindow { url, by_user } => return self.on_new_window(id, url, by_user),
            event => event,
        };
        let Some(idx) = self.index_of(id) else {
            return;
        };
        let active = id == self.active_id;
        let tab = &mut self.tabs[idx];
        match event {
            ViewEvent::Url(url) => return self.on_url(idx, from_webview_url(&url)),
            ViewEvent::Action(action) => return self.handle_action(&action, event_loop),
            ViewEvent::Http(url) => return self.load_tab_url(idx, &url),
            ViewEvent::Prepared => {
                tab.prepared = true;
                return self.load_into_view(idx);
            }
            ViewEvent::Fullscreen(on) => {
                if active {
                    self.page_fullscreen = on;
                    self.update_fullscreen();
                }
                return;
            }
            ViewEvent::History { back, forward } => {
                tab.can_back = back;
                tab.can_forward = forward;
                if back || forward {
                    // The user went somewhere else from the page that was loaded again.
                    tab.trail.forward.clear();
                }
            }
            ViewEvent::Audio(on) => {
                // The time without sound counts from now. Otherwise a tab that played for an
                // hour would be unloaded in the pause between two songs.
                if tab.audible && !on {
                    tab.last_active = Instant::now();
                }
                tab.audible = on;
            }
            ViewEvent::Download(_) | ViewEvent::Permission { .. } | ViewEvent::NewWindow { .. } => return,
            ViewEvent::Favicon(url) => tab.favicon = url,
            ViewEvent::Zoom(zoom) => tab.zoom = (zoom * 100.0).round() / 100.0,
        }
        self.push_state();
    }

    /// The tab now shows `url`: a finished navigation, Back/Forward or an in-page change.
    fn on_url(&mut self, idx: usize, url: String) {
        if !is_web_url(&url) && !is_internal_url(&url) && url != "about:blank" {
            return;
        }
        // The start page only stands in for a website that waits for Tor.
        if !self.tabs[idx].prepared || (self.tabs[idx].waiting && is_internal_url(&url)) {
            return;
        }
        let bg = self.page_bg_color(&url);
        if permissions::origin_of(&self.tabs[idx].url) != permissions::origin_of(&url) {
            self.drop_page_prompts(self.tabs[idx].id);
        }
        let tab = &mut self.tabs[idx];
        tab.place.clear();
        if let Some(view) = &tab.view {
            let _ = view.set_background_color(bg);
        }
        if tab.url != url {
            let host = |url: &str| url.split('/').nth(2).map(str::to_string);
            if host(&tab.url) != host(&url) {
                tab.favicon.clear();
            }
            if is_internal_url(&url) {
                tab.title = initial_title(&url);
            }
            tab.url = url.clone();
        }
        // The title of the new page follows in its own event.
        self.record_history(&url, "");
        if self.tabs[idx].id == self.active_id {
            self.update_window_title();
        }
        self.push_state();
    }

    fn on_load(&mut self, tab_id: u64, started: bool) {
        let Some(idx) = self.index_of(tab_id) else {
            return;
        };
        self.tabs[idx].loading = started;
        self.features_on_load(idx, started);
        if !started {
            // Same title as the page before means there was no title event.
            let (url, title) = (self.tabs[idx].url.clone(), self.tabs[idx].title.clone());
            let entry = self.history.iter_mut().find(|entry| entry.url == url);
            if let Some(entry) = entry.filter(|entry| entry.title.is_empty()) {
                entry.title = title;
                self.history_changed();
            }
            // A saved login for this page can go straight into its form.
            self.fill_login(&self.tabs[idx]);
            // The scrollbar setting may have changed since this view was created.
            if let Some(view) = self.tabs[idx].view.as_ref() {
                let bars = format!(
                    "window.__ternBars && window.__ternBars({});",
                    self.settings.show_scrollbars
                );
                let _ = view.evaluate_script(&bars);
            }
            let tab = &mut self.tabs[idx];
            if let (Some((url, x, y)), Some(view)) = (tab.scroll.take(), tab.view.as_ref()) {
                if url == tab.url {
                    let _ = view.evaluate_script(&format!("window.__ternScrollBack && window.__ternScrollBack({x}, {y});"));
                }
            }
            // `--headless` / `--mcp`: the page is loaded, read its text now. Blank and internal
            // pages are skipped (they are not what was asked for).
            let web_page = {
                let url = self.tabs[idx].url.as_str();
                !url.is_empty() && url != "about:blank" && !is_internal_url(url)
            };
            if web_page && self.headless.as_ref().is_some_and(|job| job.tab == Some(tab_id) && !job.asked) {
                if let Some(job) = self.headless.as_mut() {
                    job.asked = true;
                }
                if let Some(view) = self.tabs[idx].view.as_ref() {
                    let proxy = self.proxy.clone();
                    let _ = view.evaluate_script_with_callback(HEADLESS_TEXT_JS, move |result| {
                        let _ = proxy.send_event(UserEvent::HeadlessPage(result));
                    });
                }
            }
        }
        self.push_state();
    }

    fn on_find_result(&mut self, tab_id: u64, result: String) {
        if tab_id != self.active_id || !self.find_open {
            return;
        }
        let clean = result.trim().trim_matches('"').trim();
        let count = clean
            .parse::<f64>()
            .map(|value| value.max(0.0) as usize)
            .unwrap_or_else(|_| clean.parse::<usize>().unwrap_or(0));
        self.find_status = if self.find_query.is_empty() {
            String::new()
        } else if count == 0 {
            "No matches".to_string()
        } else if count == 1 {
            "1 match".to_string()
        } else {
            format!("{count} matches")
        };
        self.push_state();
    }
}

/// The next step of a background tab that may rest. Times are in seconds, 0 = never. Sleeping
/// always comes before unloading, because only then the engine tells if the page is busy.
fn rest_step(sleep: u64, unload: u64, tab: &Tab) -> Option<(Instant, Rest)> {
    let first = [sleep, unload].into_iter().filter(|secs| *secs > 0).min()?;
    let after = |secs: u64| tab.last_active + Duration::from_secs(secs);
    let (at, step) = if !tab.asleep {
        // A page that is still loading gets a little longer.
        (after(first + if tab.loading { 60 } else { 0 }), Rest::Check)
    } else if !tab.frozen {
        (after(first), Rest::Sleep)
    } else if unload > 0 && !tab.keep {
        (after(unload), Rest::Unload)
    } else {
        return None;
    };
    Some((tab.retry_at.map_or(at, |retry| retry.max(at)), step))
}

/// "tern://settings#downloads" is the page "tern://settings" at the place "downloads".
fn split_place(url: &str) -> (String, String) {
    match url.split_once('#').filter(|_| is_internal_url(url)) {
        Some((url, place)) => (url.to_string(), place.to_string()),
        None => (url.to_string(), String::new()),
    }
}

fn initial_title(url: &str) -> String {
    if is_internal_url(url) {
        App::internal_title(url).to_string()
    } else if url == "about:blank" {
        "New Tab".to_string()
    } else {
        "Loading…".to_string()
    }
}

fn wry_theme(dark: bool) -> wry::Theme {
    if dark {
        wry::Theme::Dark
    } else {
        wry::Theme::Light
    }
}

impl App {
    /// The window stays hidden until the UI is loaded, so it never appears empty.
    fn show_window(&mut self) {
        if let Some(window) = self.window.as_ref().filter(|_| !self.shown) {
            self.shown = true;
            if !self.silent_quiet && self.headless.is_none() && !self.mcp {
                window.set_visible(true);
                self.apply_bounds();
                self.focus_content();
            }
            // A Silent Tern started for an assistant search stays completely hidden: no window,
            // no taskbar button. Opening Silent Tern yourself later shows it (see OpenUrl).
        }
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let mono = self.silent_dir.is_some();
        let icon = |size| Icon::from_rgba(icon::rgba(size, mono), size, size).ok();
        let (mut width, mut height) = (1280.0, 820.0);
        let mut position = None;
        // Centre the window; Windows may otherwise place it partly outside the screen.
        if let Some(monitor) = event_loop.primary_monitor() {
            let scale = monitor.scale_factor();
            let screen = monitor.size().to_logical::<f64>(scale);
            width = (screen.width - 40.0).min(width);
            height = (screen.height - 90.0).min(height);
            let origin = monitor.position().to_logical::<f64>(scale);
            position = Some(winit::dpi::LogicalPosition::new(
                origin.x + (screen.width - width) / 2.0,
                origin.y + (screen.height - 40.0 - height) / 2.0,
            ));
        }
        if let Some(dir) = self.silent_dir.clone() {
            // A little smaller than Tern, and not exactly on top of it, so the normal window
            // stays visible behind.
            width = width.min(1040.0);
            height = height.min(700.0);
            if let Some(p) = position {
                position = Some(winit::dpi::LogicalPosition::new(p.x + 52.0, p.y + 46.0));
            }
            self.start_silent(&dir);
        }
        let mut attributes = Window::default_attributes()
            .with_title(if mono { "Silent Tern" } else { BRAND })
            .with_inner_size(LogicalSize::new(width, height))
            .with_min_inner_size(LogicalSize::new(720.0, 480.0))
            .with_decorations(false)
            .with_visible(false)
            .with_window_icon(icon(32))
            .with_taskbar_icon(icon(64));
        if let Some(position) = position {
            attributes = attributes.with_position(position);
        }
        let window = match event_loop.create_window(attributes) {
            Ok(window) => window,
            Err(err) => {
                eprintln!("tern: failed to create window: {err}");
                event_loop.exit();
                return;
            }
        };

        let proxy = self.proxy.clone();
        window_frame::install(&window, move || {
            let _ = proxy.send_event(UserEvent::Activated);
        });
        self.update_keymap();

        self.system_dark = match window.theme() {
            Some(WinitTheme::Light) => false,
            _ => true,
        };
        self.dark = self.resolve_dark();

        let scale = window.scale_factor();
        let size = window.inner_size().to_logical::<f64>(scale);
        let width = size.width.max(1.0);
        let height = size.height.max(1.0);
        let chrome_rect = Rect {
            position: LogicalPosition::new(0.0, 0.0).into(),
            size: WryLogicalSize::new(width, height).into(),
        };
        let init_script = format!(
            "window.__TERN_ICON__ = {};",
            json_string(&self.icon_url)
        );
        let bg = self.content_bg_color();
        // Right after another Tern (or an update from one with other engine switches) has ended,
        // its engine may need a moment to go away and refuses a new one until then.
        let mut tries = 0;
        let chrome = loop {
            let proxy = self.proxy.clone();
            let chrome = WebViewBuilder::new_with_web_context(&mut self.web_context)
                .with_incognito(mono)
                // A file or link dropped on the toolbar must not replace the UI.
                .with_navigation_handler(|url| !url.starts_with("http") && !url.starts_with("file"))
                .with_browser_accelerator_keys(false)
                .with_default_context_menus(false)
                .with_additional_browser_args(&self.browser_args)
                .with_theme(wry_theme(self.dark))
                .with_initialization_script(init_script.clone())
                .with_bounds(chrome_rect)
                .with_autoplay(true)
                .with_background_color(bg)
                .with_ipc_handler(move |request| {
                    let _ = proxy.send_event(UserEvent::Ipc {
                        tab: None,
                        trusted: true,
                        body: request.body().clone(),
                    });
                })
                .build_as_child(&window);
            tries += 1;
            if chrome.is_ok() || tries == 12 {
                break chrome;
            }
            std::thread::sleep(Duration::from_millis(250));
        };
        match chrome {
            Ok(chrome) => {
                view_events::enable_drag_regions(&chrome);
                if let Some(silent) = &self.silent {
                    // The tab strip loads website icons, so it gets the same time zone.
                    let _ = view_events::prepare(&chrome, silent.persona.clone(), || ());
                }
                let _ = chrome.load_html(CHROME_HTML);
                self.chrome = Some(chrome);
                self.sync_permissions();
                self.last_profile = self.profile_name();
            }
            Err(err) => {
                window_frame::error_box(&format!(
                    "Tern could not start its web view.\n\nIf an older version (rqute) is still open, close it first. \
                     Otherwise install or update the Microsoft Edge WebView2 Runtime.\n\n{err}"
                ));
                event_loop.exit();
                return;
            }
        }
        self.window = Some(window);
        self.activate_current();
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => {
                self.ask_quit(event_loop);
            }
            WindowEvent::Resized(_) => {
                // A minimized window has no size. The pages keep theirs, so they do not lay out
                // for nothing.
                let minimized = self.window.as_ref().and_then(|window| window.is_minimized()).unwrap_or(false);
                self.park(minimized);
                if minimized {
                    return;
                }
                self.apply_bounds();
                let maximized = self
                    .window
                    .as_ref()
                    .map(|window| window.is_maximized())
                    .unwrap_or(false);
                if maximized != self.last_maximized {
                    self.last_maximized = maximized;
                    self.push_state();
                }
            }
            WindowEvent::ScaleFactorChanged { .. } => self.apply_bounds(),
            WindowEvent::ThemeChanged(theme) => {
                self.system_dark = theme == WinitTheme::Dark;
                let new_dark = self.resolve_dark();
                if new_dark != self.dark {
                    self.dark = new_dark;
                    self.pages_dirty.set(true);
                    self.apply_theme();
                    self.reload_active_page();
                }
                self.push_state();
            }
            _ => {}
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Ipc { tab, trusted, body } => self.handle_ipc(tab, trusted, &body, event_loop),
            UserEvent::Title { tab, title } => self.on_title(tab, title),
            UserEvent::View { tab, event } => self.on_view_event(tab, event, event_loop),
            UserEvent::Activated => {
                if self.find_open {
                    if let Some(chrome) = &self.chrome {
                        let _ = chrome.focus();
                    }
                } else {
                    self.focus_content();
                }
            }
            UserEvent::Load { tab, started } => self.on_load(tab, started),
            UserEvent::PermissionsChanged => self.permissions_changed(),
            UserEvent::Exceptions(list) => self.on_exceptions(list),
            UserEvent::CheckPage { tab, found } => self.on_check_page(tab, found),
            UserEvent::PageInfo(answer) => self.on_page_info(&answer),
            UserEvent::PageData { tab, data } => {
                // The page may have changed since it asked.
                let page = if self.silent.is_some() { SETTINGS_URL } else { PRIVACY_URL };
                if self.index_of(tab).is_some_and(|idx| self.tabs[idx].url == page) {
                    self.send_page_data(tab, &data);
                }
            }
            UserEvent::SiteCleared { tab, site } => self.on_site_cleared(tab, &site),
            UserEvent::ProfileDeleted { tab, result } => {
                self.more_profile_changed();
                self.reply(Some(tab), result);
            }
            UserEvent::FindResult { tab, result } => self.on_find_result(tab, result),
            UserEvent::TabCheck { tab, answer } => self.on_tab_check(tab, &answer),
            UserEvent::TabSlept { tab, agreed } => self.on_tab_slept(tab, agreed),
            UserEvent::TabHistory { tab, step, answer } => self.on_tab_history(tab, step, &answer),
            UserEvent::Memory { tab, engine } => self.on_memory(tab, &engine),
            UserEvent::OpenUrl { url, quiet } => {
                // Take the place of an untouched start page.
                let unused = self.tabs.iter().all(|tab| matches!(tab.url.as_str(), START_URL | TUTORIAL_URL));
                let start = self.tabs.iter().position(|tab| tab.url == START_URL).filter(|_| unused);
                if let Some(idx) = start.filter(|_| !url.is_empty()) {
                    self.switch_to(self.tabs[idx].id);
                    self.navigate_tab_input(idx, &url);
                } else {
                    self.new_tab(Some(&url));
                }
                if !quiet {
                    if let Some(window) = &self.window {
                        // A Silent Tern started hidden for an assistant search shows up now.
                        window.set_visible(true);
                        window.set_minimized(false);
                        window.focus_window();
                    }
                }
            }
            UserEvent::Tor(status) => self.on_tor(status),
            UserEvent::Assistant(event) => self.on_assistant(event),
            UserEvent::AssistantPage { question, result } => self.on_assistant_page(question, result),
            UserEvent::HeadlessPage(result) => self.on_headless_page(result, event_loop),
            UserEvent::McpLine(line) => self.on_mcp_line(&line),
            UserEvent::McpEnd => {
                if self.headless.is_none() {
                    event_loop.exit();
                } else {
                    // Let the pending fetch answer first.
                    self.mcp_closing = true;
                }
            }
            UserEvent::UpdateChecked(result) => self.on_update_checked(result),
            UserEvent::UpdateProgress(done, total) => {
                self.update.progress = done;
                if total > 0 {
                    self.update.total = total;
                }
                self.push_update_ui();
            }
            UserEvent::UpdateDownloaded(result) => self.on_update_downloaded(result, event_loop),
            UserEvent::Quit => event_loop.exit(),
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if !self.shown && self.started.elapsed() > Duration::from_secs(5) {
            self.show_window();
        }
        self.tend_tabs();
        self.look_again();
        if self.ui_dirty.get() {
            // Tabs may have changed too; save_all compares before writing.
            self.save_at.get_or_insert(Instant::now() + SAVE_DELAY);
        }
        self.flush_ui();
        if self.quit_at.is_some_and(|at| at <= Instant::now()) {
            event_loop.exit();
            return;
        }
        if self.save_at.is_some_and(|at| at <= Instant::now()) {
            self.save_all();
        }
        // Next frame of a running page slide, if there is one.
        let slide_at = self.tick_slide();
        // A hidden CLI / MCP page load that never finishes must not hang an agent.
        if let Some((mcp_id, slow)) = self
            .headless
            .as_ref()
            .map(|job| (job.mcp_id.clone(), job.started.elapsed() > Duration::from_secs(25)))
        {
            if slow {
                self.headless = None;
                match mcp_id {
                    Some(id) => {
                        self.mcp_error(&id, -32000, "The page took too long to load.");
                        if self.mcp_closing {
                            event_loop.exit();
                        }
                    }
                    None => {
                        eprintln!("tern: the page took too long to load");
                        std::process::exit(1);
                    }
                }
            }
        }
        // One quiet update check a few seconds after start (never in Silent Tern).
        if !self.update_auto_done.get() && self.shown && self.silent.is_none() && self.started.elapsed() > Duration::from_secs(8) {
            self.update_auto_done.set(true);
            if matches!(self.update.phase, "idle") {
                self.start_update_check(true);
            }
        }
        // Sleep until something is due, or for good.
        let next = [
            self.next_tab_step(),
            self.more.next_look(),
            self.save_at,
            self.quit_at,
            slide_at,
            (!self.shown).then(|| Instant::now() + Duration::from_secs(1)),
        ]
        .into_iter()
        .flatten()
        .min();
        event_loop.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

fn is_onion(url: &str) -> bool {
    let host = url.split('/').nth(2).unwrap_or("");
    host.split(':').next().is_some_and(|host| host.ends_with(".onion"))
}

const SILENT_PREFIX: &str = "tern-silent-";

/// Removes profiles of Silent Terns that crashed.
fn remove_old_silent_profiles() {
    for entry in std::fs::read_dir(std::env::temp_dir()).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let pid = name.strip_prefix(SILENT_PREFIX).and_then(|rest| rest.split('-').next()?.parse().ok());
        if pid.is_some_and(|pid| !window_frame::process_runs(pid)) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Runs inside the freshly downloaded Tern: waits for the old Tern to end, puts itself in its
/// place and starts it again. The new Tern is shown, then the helper quits by itself.
fn apply_update(target: &str, pid: u32) {
    if target.is_empty() {
        return;
    }
    if pid != 0 {
        let begin = Instant::now();
        while window_frame::process_runs(pid) && begin.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(150));
        }
    }
    std::thread::sleep(Duration::from_millis(300));
    let Ok(me) = std::env::current_exe() else {
        return;
    };
    let mut copied = false;
    for _ in 0..40 {
        // The old process may need a moment to let go of its exe.
        if std::fs::copy(&me, target).is_ok() {
            copied = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    if copied {
        let _ = Command::new(target).spawn();
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let first = args.next().unwrap_or_default();
    // Update helper mode: this process is the downloaded Tern, not a browser window.
    if first == "--apply-update" {
        let target = args.next().unwrap_or_default();
        let pid = args.next().and_then(|text| text.parse::<u32>().ok()).unwrap_or(0);
        apply_update(&target, pid);
        return;
    }
    // For agents: `--headless [--json] <url>` loads one page in a hidden window and prints its
    // text; `--mcp` is a small MCP server on stdin/stdout (tool: fetch_page).
    if first == "--headless" {
        let mut json = false;
        let mut url = String::new();
        for arg in args.by_ref() {
            if arg == "--json" {
                json = true;
            } else if url.is_empty() {
                url = arg;
            }
        }
        if url.is_empty() {
            write_cli_output("usage: tern --headless [--json] <url>");
            std::process::exit(2);
        }
        if !url.starts_with("http://") && !url.starts_with("https://") {
            url = format!("https://{url}");
        }
        let job = Headless {
            json,
            mcp_id: None,
            url: url.clone(),
            tab: None,
            started: Instant::now(),
            asked: false,
            tries: 0,
        };
        run(None, Some(job), false);
        return;
    }
    if first == "--mcp" {
        run(None, None, true);
        return;
    }
    let silent = (first == "--silent").then(|| {
        window_frame::use_own_taskbar_button("Tern.Silent");
        let name = format!("{SILENT_PREFIX}{}-{:x}", std::process::id(), tools::random_u64());
        // --silent [--quiet] [address]: --quiet starts as a taskbar button without taking focus.
        let mut url = args.next().unwrap_or_default();
        let mut quiet = false;
        if url == "--quiet" {
            quiet = true;
            url = args.next().unwrap_or_default();
        }
        (std::env::temp_dir().join(name), url, quiet)
    });
    // Decided before any thread runs, because it takes the choice out of the environment.
    let base = config::base_dir();
    profiles::current(&base);
    std::thread::spawn(move || {
        remove_old_silent_profiles();
        profiles::sweep(&base);
    });
    run(silent.as_ref().map(|(dir, url, quiet)| (dir.as_path(), url.clone(), *quiet)), None, false);
    if let Some((dir, _, _)) = silent {
        // The browser engine needs a moment to let go of its files.
        for _ in 0..60 {
            if !dir.exists() || std::fs::remove_dir_all(&dir).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}

/// Writes one line of CLI / MCP output to stdout. A GUI-subsystem Tern started from a console
/// can have no usable stdout handle, so it then attaches to the parent console and writes there.
fn write_cli_output(text: &str) {
    use std::io::Write;
    use windows_sys::Win32::System::Console::{AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE};
    let handle = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
    let usable = handle != 0 && handle != -1;
    if usable {
        let stdout = std::io::stdout();
        let mut lock = stdout.lock();
        let _ = writeln!(lock, "{text}");
        let _ = lock.flush();
        return;
    }
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    if let Ok(mut out) = std::fs::OpenOptions::new().write(true).open("CONOUT$") {
        let _ = out.write_all(text.as_bytes());
        let _ = out.write_all(b"\r\n");
    }
}

fn run(silent: Option<(&Path, String, bool)>, headless: Option<Headless>, mcp: bool) {
    let event_loop = match EventLoop::<UserEvent>::with_user_event().build() {
        Ok(event_loop) => event_loop,
        Err(err) => {
            eprintln!("tern: failed to start event loop: {err}");
            return;
        }
    };
    event_loop.set_control_flow(ControlFlow::Wait);
    let proxy = event_loop.create_proxy();
    let mut app = App::new(proxy, silent, headless, mcp);
    app.start_cli();
    if let Err(err) = event_loop.run_app(&mut app) {
        eprintln!("tern: event loop error: {err}");
    }
    // Another profile or a new identity: everything is saved, so it can open now.
    let (relaunch, cli_dir) = (app.more.relaunch.take(), app.cli_dir.clone());
    if let Some(relaunch) = relaunch {
        drop(app);
        let started = std::env::current_exe().and_then(|exe| {
            let mut command = Command::new(exe);
            match relaunch {
                Relaunch::Profile(profile) => command.env(profiles::ENV, profile),
                Relaunch::Silent => command
                    .arg("--silent")
                    .stdin(Stdio::null())
                    .env(profiles::ENV, profiles::current(&config::base_dir())),
            };
            command.spawn()
        });
        match started {
            Ok(child) => window_frame::allow_foreground(child.id()),
            Err(err) => window_frame::error_box(&format!("Tern could not open again: {err}\n\nPlease start it yourself.")),
        }
    }
    // The throwaway profile of a CLI / MCP run goes away with the process.
    if let Some(dir) = cli_dir {
        for _ in 0..12 {
            if std::fs::remove_dir_all(&dir).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_tabs_sleep_then_unload() {
        let mut tab = Tab::new(1, "https://a.com/".into(), "a".into(), false);
        let at = |tab: &Tab, secs: u64| tab.last_active + Duration::from_secs(secs);
        assert_eq!(rest_step(60, 300, &tab), Some((at(&tab, 60), Rest::Check)));
        // Sleeping is off, but the page is still asked and frozen right before it is unloaded.
        assert_eq!(rest_step(0, 300, &tab), Some((at(&tab, 300), Rest::Check)));
        assert_eq!(rest_step(600, 300, &tab), Some((at(&tab, 300), Rest::Check)));
        assert_eq!(rest_step(0, 0, &tab), None);

        // The engine refused: never unloaded, only asked again.
        tab.asleep = true;
        tab.retry_at = Some(at(&tab, 120));
        assert_eq!(rest_step(60, 100, &tab), Some((at(&tab, 120), Rest::Sleep)));

        tab.frozen = true;
        tab.retry_at = None;
        assert_eq!(rest_step(60, 300, &tab), Some((at(&tab, 300), Rest::Unload)));
        assert_eq!(rest_step(60, 0, &tab), None);
        // Unsaved input.
        tab.keep = true;
        assert_eq!(rest_step(60, 300, &tab), None);
    }
}
