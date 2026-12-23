//! Browser profiles. Each one is a folder of its own with settings, history, bookmarks, password
//! vault, session and the engine's cookies and website storage. A running Tern uses exactly one;
//! switching starts Tern again with the other folder.
//!
//! The first profile ("default") is the data folder itself, so existing data stays where it is.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::config::{load_json, save_json};

pub const DEFAULT: &str = "default";
/// Tells a new Tern process which profile to use.
pub const ENV: &str = "TERN_PROFILE";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Profiles {
    pub active: String,
    pub list: Vec<Profile>,
}

fn file(base: &Path) -> PathBuf {
    base.join("profiles.json")
}

fn valid_id(id: &str) -> bool {
    id == DEFAULT || id.len() == 17 && id.starts_with('p') && id[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn dir(base: &Path, id: &str) -> PathBuf {
    if id == DEFAULT || !valid_id(id) {
        base.to_path_buf()
    } else {
        base.join("profiles").join(id)
    }
}

pub fn load(base: &Path) -> Profiles {
    let mut profiles: Profiles = load_json(&file(base));
    profiles.list.retain(|profile| valid_id(&profile.id));
    if !profiles.list.iter().any(|profile| profile.id == DEFAULT) {
        profiles.list.insert(0, Profile { id: DEFAULT.into(), name: "Personal".into() });
    }
    if !profiles.list.iter().any(|profile| profile.id == profiles.active) {
        profiles.active = DEFAULT.into();
    }
    profiles
}

/// The profile of this process. Fixed at the first call.
pub fn current(base: &Path) -> &'static str {
    static CURRENT: OnceLock<String> = OnceLock::new();
    CURRENT.get_or_init(|| {
        let profiles = load(base);
        let wanted = std::env::var(ENV).unwrap_or_default();
        // Programs opened from Tern must not inherit it.
        std::env::remove_var(ENV);
        let known = profiles.list.iter().any(|profile| profile.id == wanted);
        if known { wanted } else { profiles.active }
    })
}

fn check_name(profiles: &Profiles, name: &str, id: &str) -> Result<String, String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() || name.chars().any(char::is_control) {
        return Err("Type a name for the profile.".into());
    }
    if name.chars().count() > 40 {
        return Err("The name is too long (40 characters at most).".into());
    }
    if profiles.list.iter().any(|other| other.id != id && other.name.to_lowercase() == name.to_lowercase()) {
        return Err(format!("There already is a profile called {name}."));
    }
    Ok(name)
}

pub fn create(base: &Path, name: &str) -> Result<Profile, String> {
    let mut profiles = load(base);
    let name = check_name(&profiles, name, "")?;
    let profile = Profile { id: format!("p{:016x}", crate::tools::random_u64()), name };
    fs::create_dir_all(dir(base, &profile.id)).map_err(|err| format!("The profile folder could not be created: {err}"))?;
    profiles.list.push(profile.clone());
    save_json(&file(base), &profiles)?;
    Ok(profile)
}

pub fn rename(base: &Path, id: &str, name: &str) -> Result<(), String> {
    let mut profiles = load(base);
    let name = check_name(&profiles, name, id)?;
    let profile = profiles.list.iter_mut().find(|profile| profile.id == id).ok_or("This profile no longer exists.")?;
    profile.name = name;
    save_json(&file(base), &profiles)
}

/// The profile Tern opens with the next time.
pub fn set_active(base: &Path, id: &str) -> Result<(), String> {
    let mut profiles = load(base);
    if !profiles.list.iter().any(|profile| profile.id == id) {
        return Err("This profile no longer exists.".into());
    }
    if !dir(base, id).is_dir() {
        fs::create_dir_all(dir(base, id)).map_err(|err| format!("The profile folder cannot be opened: {err}"))?;
    }
    profiles.active = id.into();
    save_json(&file(base), &profiles)
}

/// Deletes a profile with everything in it. Moving the folder aside first makes it all or
/// nothing: it fails while another Tern still uses the profile.
pub fn delete(base: &Path, id: &str) -> Result<(), String> {
    let mut profiles = load(base);
    if id == DEFAULT {
        return Err("The first profile cannot be deleted. Its data can be cleared on tern://privacy.".into());
    }
    if id == current(base) {
        return Err("This profile is open. Switch to another one first.".into());
    }
    if !valid_id(id) || !profiles.list.iter().any(|profile| profile.id == id) {
        return Err("This profile no longer exists.".into());
    }
    let folder = dir(base, id);
    let trash = folder.with_extension("deleted");
    if folder.exists() {
        fs::rename(&folder, &trash).map_err(|_| {
            "The profile is still in use. Close other Tern windows, wait a moment and try again.".to_string()
        })?;
    }
    profiles.list.retain(|profile| profile.id != id);
    if profiles.active == id {
        profiles.active = DEFAULT.into();
    }
    save_json(&file(base), &profiles)?;
    fs::remove_dir_all(&trash).or_else(|err| if trash.exists() { Err(err) } else { Ok(()) }).map_err(|err| {
        format!("The profile was removed, but some of its files are left in {}: {err}", trash.display())
    })
}

/// Finishes deletions that were interrupted.
pub fn sweep(base: &Path) {
    for entry in fs::read_dir(base.join("profiles")).into_iter().flatten().flatten() {
        if entry.path().extension().is_some_and(|ext| ext == "deleted") {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_have_their_own_folders() {
        let base = std::env::temp_dir().join(format!("tern-profiles-{:x}", crate::tools::random_u64()));
        fs::create_dir_all(&base).unwrap();
        assert_eq!(current(&base), DEFAULT);
        assert_eq!(dir(&base, DEFAULT), base);
        fs::write(base.join("history.json"), "[]").unwrap();

        let work = create(&base, "  Work  ").unwrap();
        assert_eq!(work.name, "Work");
        assert!(create(&base, "work").is_err() && create(&base, " ").is_err());
        assert_ne!(dir(&base, &work.id), base);
        rename(&base, &work.id, "Job").unwrap();
        set_active(&base, &work.id).unwrap();
        assert_eq!(load(&base).active, work.id);

        for bad in [DEFAULT, "p../../../../../x", "nope"] {
            assert!(delete(&base, bad).is_err(), "{bad}");
        }
        fs::write(dir(&base, &work.id).join("history.json"), "[]").unwrap();
        delete(&base, &work.id).unwrap();
        assert!(!dir(&base, &work.id).exists() && base.join("history.json").exists());
        assert_eq!(load(&base).active, DEFAULT);
        assert_eq!(load(&base).list.len(), 1);
        fs::remove_dir_all(&base).unwrap();
    }
}
