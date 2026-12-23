//! Website shortcuts for tern://shortcuts and the start page. Separate from bookmarks.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::{load_json, save_json, Settings};
use crate::util::{resolve_url, search_url};

const MAX: usize = 500;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shortcut {
    pub id: u64,
    pub name: String,
    pub url: String,
    /// Address of the icon; empty: the website's own /favicon.ico.
    pub icon: String,
    /// Folder id, 0 = none.
    pub group: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Group {
    pub id: u64,
    pub name: String,
}

/// The order of `items` is the order on the page.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Shortcuts {
    pub groups: Vec<Group>,
    pub items: Vec<Shortcut>,
}

fn file(dir: &Path) -> PathBuf {
    dir.join("shortcuts.json")
}

fn clean(name: &str, max: usize) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()
}

/// Icons are only ever loaded as pictures.
fn clean_icon(icon: &str) -> String {
    let icon = icon.trim();
    let web = icon.starts_with("https://") || icon.starts_with("http://");
    let ok = (web && icon.len() <= 2000) || (icon.starts_with("data:image/") && icon.len() <= 60_000);
    if ok { icon.to_string() } else { String::new() }
}

impl Shortcuts {
    pub fn load(dir: &Path) -> Self {
        load_json(&file(dir))
    }

    pub fn store(&self, dir: &Path) -> Result<(), String> {
        save_json(&file(dir), self)
    }

    fn new_id(&self) -> u64 {
        self.items.iter().map(|item| item.id).chain(self.groups.iter().map(|group| group.id)).max().unwrap_or(0) + 1
    }

    fn known_group(&self, id: u64) -> u64 {
        if self.groups.iter().any(|group| group.id == id) { id } else { 0 }
    }

    /// Adds a shortcut (id 0) or changes one.
    pub fn save_item(&mut self, mut item: Shortcut, settings: &Settings) -> Result<(), String> {
        let typed = item.url.trim();
        let url = resolve_url(typed, settings);
        let web = url.starts_with("https://") || url.starts_with("http://");
        if typed.is_empty() || !web || url == search_url(settings, typed) {
            return Err("Type a website address, for example example.com.".into());
        }
        if url.len() > 4000 {
            return Err("The address is too long.".into());
        }
        item.url = url;
        item.name = clean(&item.name, 80);
        if item.name.is_empty() {
            item.name = crate::passwords::host_of(&item.url);
        }
        if !item.icon.trim().is_empty() {
            item.icon = clean_icon(&item.icon);
            if item.icon.is_empty() {
                return Err("The icon must be the address of a picture (https://...).".into());
            }
        }
        item.group = self.known_group(item.group);
        if item.id == 0 {
            if self.items.len() >= MAX {
                return Err(format!("There is room for {MAX} shortcuts."));
            }
            item.id = self.new_id();
            self.items.push(item);
            return Ok(());
        }
        let slot = self.items.iter_mut().find(|other| other.id == item.id).ok_or("This shortcut no longer exists.")?;
        *slot = item;
        Ok(())
    }

    pub fn remove_item(&mut self, id: u64) {
        self.items.retain(|item| item.id != id);
    }

    /// Puts a shortcut into a folder, before another shortcut or at the end.
    pub fn move_item(&mut self, id: u64, group: u64, before: Option<u64>) {
        let Some(from) = self.items.iter().position(|item| item.id == id) else { return };
        if before == Some(id) {
            return;
        }
        let mut item = self.items.remove(from);
        item.group = self.known_group(group);
        let to = before.and_then(|before| self.items.iter().position(|item| item.id == before));
        self.items.insert(to.unwrap_or(self.items.len()), item);
    }

    /// Adds a folder (id 0) or renames one.
    pub fn save_group(&mut self, id: u64, name: &str) -> Result<(), String> {
        let name = clean(name, 60);
        if name.is_empty() {
            return Err("Type a name for the folder.".into());
        }
        if self.groups.iter().any(|group| group.id != id && group.name.to_lowercase() == name.to_lowercase()) {
            return Err(format!("There already is a folder called {name}."));
        }
        if id == 0 {
            let id = self.new_id();
            self.groups.push(Group { id, name });
            return Ok(());
        }
        self.groups.iter_mut().find(|group| group.id == id).ok_or("This folder no longer exists.")?.name = name;
        Ok(())
    }

    /// Deletes a folder; its shortcuts stay, without a folder.
    pub fn remove_group(&mut self, id: u64) {
        self.groups.retain(|group| group.id != id);
        for item in self.items.iter_mut().filter(|item| item.group == id) {
            item.group = 0;
        }
    }

    pub fn move_group(&mut self, id: u64, up: bool) {
        let Some(at) = self.groups.iter().position(|group| group.id == id) else { return };
        let to = if up { at.checked_sub(1) } else { Some(at + 1).filter(|to| *to < self.groups.len()) };
        if let Some(to) = to {
            self.groups.swap(at, to);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_edit_move_delete() {
        let settings = Settings::default();
        let mut all = Shortcuts::default();
        let item = |name: &str, url: &str| Shortcut { name: name.into(), url: url.into(), ..Shortcut::default() };
        for bad in ["", "two words", "nodot", "javascript:alert(1)", "tern://settings", "file:///c:/x"] {
            assert!(all.save_item(item("x", bad), &settings).is_err(), "{bad}");
        }
        all.save_item(item("", "example.com/a"), &settings).unwrap();
        all.save_item(item("B", "http://localhost:3000"), &settings).unwrap();
        assert_eq!((all.items[0].name.as_str(), all.items[0].url.as_str()), ("example.com", "https://example.com/a"));
        all.save_group(0, "Work").unwrap();
        assert!(all.save_group(0, "work").is_err());
        let (a, b, work) = (all.items[0].id, all.items[1].id, all.groups[0].id);
        assert!(a != b && b != work);
        all.move_item(b, work, Some(a));
        assert_eq!((all.items[0].id, all.items[0].group), (b, work));
        all.move_item(b, 999, None);
        assert_eq!((all.items[1].id, all.items[1].group), (b, 0));
        all.move_item(a, work, Some(a));
        all.move_item(a, work, None);
        all.remove_group(work);
        assert!(all.items.iter().all(|item| item.group == 0));
        let mut edit = all.items[0].clone();
        edit.icon = "javascript:x".into();
        assert!(all.save_item(edit.clone(), &settings).is_err());
        edit.icon = "https://example.com/i.png".into();
        all.save_item(edit, &settings).unwrap();
        all.remove_item(a);
        assert_eq!(all.items.len(), 1);
    }
}
