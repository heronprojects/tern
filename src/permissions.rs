//! Per-site permissions. The user's choices are kept in `permissions.json` of the profile and
//! handed to the engine, which enforces them. Whatever the engine still asks about is answered
//! from the same list, or by the user through a bar above the page.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde::{Deserialize, Serialize};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    take_pwstr, GetNonDefaultPermissionSettingsCompletedHandler, PermissionRequestedEventHandler,
    SetPermissionStateCompletedHandler,
};
use windows_core::{Interface, HSTRING, PWSTR};

use crate::config::{load_json, save_json};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Ask,
    Allow,
    Block,
}

impl State {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "ask" => Some(Self::Ask),
            "allow" => Some(Self::Allow),
            "block" => Some(Self::Block),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Ask => "Ask",
            Self::Allow => "Allow",
            Self::Block => "Block",
        }
    }

    fn engine(self) -> COREWEBVIEW2_PERMISSION_STATE {
        match self {
            Self::Ask => COREWEBVIEW2_PERMISSION_STATE_DEFAULT,
            Self::Allow => COREWEBVIEW2_PERMISSION_STATE_ALLOW,
            Self::Block => COREWEBVIEW2_PERMISSION_STATE_DENY,
        }
    }
}

pub struct Kind {
    pub id: &'static str,
    pub label: &'static str,
    /// Completes "example.com wants to ...".
    pub wish: &'static str,
    /// None: pop-ups, which Tern decides itself.
    engine: Option<COREWEBVIEW2_PERMISSION_KIND>,
}

const fn kind(id: &'static str, label: &'static str, wish: &'static str, engine: Option<COREWEBVIEW2_PERMISSION_KIND>) -> Kind {
    Kind { id, label, wish, engine }
}

pub const POPUPS: &str = "popups";

pub const KINDS: &[Kind] = &[
    kind("camera", "Camera", "use your camera", Some(COREWEBVIEW2_PERMISSION_KIND_CAMERA)),
    kind("microphone", "Microphone", "use your microphone", Some(COREWEBVIEW2_PERMISSION_KIND_MICROPHONE)),
    kind("location", "Location", "know your location", Some(COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION)),
    kind("notifications", "Notifications", "show notifications", Some(COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS)),
    kind("clipboard", "Clipboard", "read your clipboard", Some(COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ)),
    kind(POPUPS, "Pop-ups", "open a pop-up", None),
    kind(
        "downloads",
        "Automatic downloads",
        "download several files",
        Some(COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS),
    ),
    kind("files", "File editing", "change files on your PC", Some(COREWEBVIEW2_PERMISSION_KIND_FILE_READ_WRITE)),
    kind("sensors", "Motion sensors", "use motion sensors", Some(COREWEBVIEW2_PERMISSION_KIND_OTHER_SENSORS)),
    kind("fonts", "Installed fonts", "see your installed fonts", Some(COREWEBVIEW2_PERMISSION_KIND_LOCAL_FONTS)),
    kind("midi", "MIDI devices", "control MIDI devices", Some(COREWEBVIEW2_PERMISSION_KIND_MIDI_SYSTEM_EXCLUSIVE_MESSAGES)),
    kind("windows", "Window placement", "manage windows on your screens", Some(COREWEBVIEW2_PERMISSION_KIND_WINDOW_MANAGEMENT)),
];

pub fn by_id(id: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|kind| kind.id == id)
}

/// `https://example.com` or `http://localhost:3000`. None for everything that is not a website.
pub fn origin_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.trim().split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if !matches!(scheme.as_str(), "http" | "https") {
        return None;
    }
    let authority = rest.split(['/', '?', '#', '\\']).next()?.rsplit('@').next()?.to_ascii_lowercase();
    let default = if scheme == "https" { ":443" } else { ":80" };
    let authority = authority.strip_suffix(default).unwrap_or(&authority);
    let odd = |c: char| c.is_whitespace() || c.is_control() || "\"'<>".contains(c);
    if authority.is_empty() || authority.contains(odd) || authority.starts_with("ternui.") {
        return None;
    }
    Some(format!("{scheme}://{authority}"))
}

/// Origin -> permission -> allow or block. "Ask" is the absence of an entry.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Permissions {
    pub sites: BTreeMap<String, BTreeMap<String, State>>,
}

impl Permissions {
    fn file(dir: &Path) -> PathBuf {
        dir.join("permissions.json")
    }

    pub fn load(dir: &Path) -> Self {
        let mut all: Self = load_json(&Self::file(dir));
        all.sites.retain(|origin, list| {
            list.retain(|id, state| by_id(id).is_some() && *state != State::Ask);
            !list.is_empty() && origin_of(origin).as_deref() == Some(origin)
        });
        all
    }

    pub fn store(&self, dir: &Path) -> Result<(), String> {
        save_json(&Self::file(dir), self)
    }

    pub fn get(&self, origin: &str, id: &str) -> State {
        self.sites.get(origin).and_then(|list| list.get(id)).copied().unwrap_or(State::Ask)
    }

    pub fn set(&mut self, origin: &str, id: &str, state: State) {
        let list = self.sites.entry(origin.to_string()).or_default();
        if state == State::Ask {
            list.remove(id);
        } else {
            list.insert(id.to_string(), state);
        }
        if list.is_empty() {
            self.sites.remove(origin);
        }
    }
}

struct Pending {
    origin: String,
    id: &'static str,
    args: ICoreWebView2PermissionRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
}

/// The list plus the requests that wait for an answer.
#[derive(Default)]
pub struct Gate {
    pub list: Permissions,
    pending: HashMap<u64, Pending>,
    next: u64,
}

pub type SharedGate = Rc<RefCell<Gate>>;

/// Answers a waiting request, and every other one for the same thing from the same website.
pub fn answer(gate: &SharedGate, request: u64, allow: bool) {
    let done: Vec<Pending> = {
        let mut gate = gate.borrow_mut();
        let Some(first) = gate.pending.remove(&request) else { return };
        let same: Vec<u64> = gate
            .pending
            .iter()
            .filter(|(_, other)| other.origin == first.origin && other.id == first.id)
            .map(|(key, _)| *key)
            .collect();
        std::iter::once(first).chain(same.iter().filter_map(|key| gate.pending.remove(key)).collect::<Vec<_>>()).collect()
    };
    let state = if allow { State::Allow } else { State::Block };
    for item in done {
        unsafe {
            let _ = item.args.SetState(state.engine());
            let _ = item.deferral.Complete();
        }
    }
}

/// Decides every permission request of a view. `ask` gets the request number, the website and the
/// permission when the user has to decide.
pub fn attach(webview: &ICoreWebView2, gate: SharedGate, ask: impl Fn(u64, String, &'static str) + 'static) -> windows_core::Result<()> {
    let mut token = 0i64;
    unsafe {
        webview.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut engine = COREWEBVIEW2_PERMISSION_KIND::default();
                args.PermissionKind(&mut engine)?;
                let mut url = PWSTR::null();
                args.Uri(&mut url)?;
                let origin = origin_of(&take_pwstr(url));
                let known = KINDS.iter().find(|kind| kind.engine == Some(engine));
                let (Some(kind), Some(origin)) = (known, origin) else {
                    // Something newer than this list, or not a website.
                    return args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
                };
                // Otherwise the engine would remember an "Allow once" for ever.
                if let Ok(args) = args.cast::<ICoreWebView2PermissionRequestedEventArgs3>() {
                    args.SetSavesInProfile(false)?;
                }
                let state = gate.borrow().list.get(&origin, kind.id);
                if state != State::Ask {
                    return args.SetState(state.engine());
                }
                let deferral = args.GetDeferral()?;
                let request = {
                    let mut gate = gate.borrow_mut();
                    gate.next += 1;
                    let request = gate.next;
                    let pending = Pending { origin: origin.clone(), id: kind.id, args, deferral };
                    gate.pending.insert(request, pending);
                    request
                };
                ask(request, origin, kind.id);
                Ok(())
            })),
            &mut token,
        )
    }
}

fn profile(webview: &ICoreWebView2) -> windows_core::Result<ICoreWebView2Profile4> {
    unsafe { webview.cast::<ICoreWebView2_13>()?.Profile()?.cast() }
}

/// Hands one choice to the engine, so that websites also see it before they ask.
pub fn apply(webview: &ICoreWebView2, origin: &str, id: &str, state: State) {
    let Some(engine) = by_id(id).and_then(|kind| kind.engine) else { return };
    let Ok(profile) = profile(webview) else { return };
    // File editing cannot be stored in the engine; `attach` still answers it from the list.
    let handler = SetPermissionStateCompletedHandler::create(Box::new(|_| Ok(())));
    let _ = unsafe { profile.SetPermissionState(engine, &HSTRING::from(origin), state.engine(), &handler) };
}

/// Once per start: takes over what the engine remembers from before Tern had this list, then
/// hands it the whole list. `changed` runs if something was taken over.
pub fn sync(webview: &ICoreWebView2, gate: SharedGate, changed: impl FnOnce() + 'static) -> windows_core::Result<()> {
    let engine_side = webview.clone();
    let handler = GetNonDefaultPermissionSettingsCompletedHandler::create(Box::new(move |_, found| {
        let mut added = false;
        let mut count = 0;
        if let Some(found) = &found {
            unsafe { found.Count(&mut count)? };
        }
        for item in (0..count).filter_map(|i| unsafe { found.as_ref()?.GetValueAtIndex(i).ok() }) {
            let (mut kind, mut state) = (COREWEBVIEW2_PERMISSION_KIND::default(), COREWEBVIEW2_PERMISSION_STATE::default());
            let mut origin = PWSTR::null();
            unsafe {
                item.PermissionKind(&mut kind)?;
                item.PermissionState(&mut state)?;
                item.PermissionOrigin(&mut origin)?;
            }
            let state = match state {
                COREWEBVIEW2_PERMISSION_STATE_ALLOW => State::Allow,
                COREWEBVIEW2_PERMISSION_STATE_DENY => State::Block,
                _ => continue,
            };
            let kind = KINDS.iter().find(|known| known.engine == Some(kind));
            if let (Some(kind), Some(origin)) = (kind, origin_of(&take_pwstr(origin))) {
                let mut gate = gate.borrow_mut();
                if gate.list.get(&origin, kind.id) == State::Ask {
                    gate.list.set(&origin, kind.id, state);
                    added = true;
                }
            }
        }
        let list = gate.borrow().list.clone();
        for (origin, permissions) in &list.sites {
            for (id, state) in permissions {
                apply(&engine_side, origin, id, *state);
            }
        }
        if added {
            changed();
        }
        Ok(())
    }));
    unsafe { profile(webview)?.GetNonDefaultPermissionSettings(&handler) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins() {
        assert_eq!(origin_of("https://Example.com:443/a?b").as_deref(), Some("https://example.com"));
        assert_eq!(origin_of("http://localhost:3000").as_deref(), Some("http://localhost:3000"));
        assert_ne!(origin_of("https://a.com"), origin_of("http://a.com"));
        for bad in ["tern://settings", "http://ternui.start/", "file:///c:/x", "a.com", "https://", "https://a b/"] {
            assert_eq!(origin_of(bad), None, "{bad}");
        }
    }

    #[test]
    fn saved_choices() {
        let dir = std::env::temp_dir().join(format!("tern-permissions-{:x}", crate::tools::random_u64()));
        let mut all = Permissions::default();
        all.set("https://a.com", "camera", State::Allow);
        all.set("https://a.com", "location", State::Block);
        all.set("https://b.com", "camera", State::Block);
        all.set("https://b.com", "camera", State::Ask);
        all.store(&dir).unwrap();
        let again = Permissions::load(&dir);
        assert_eq!(again.get("https://a.com", "camera"), State::Allow);
        assert_eq!(again.get("https://a.com", "location"), State::Block);
        assert_eq!(again.get("https://sub.a.com", "camera"), State::Ask);
        assert_eq!(again.sites.len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
