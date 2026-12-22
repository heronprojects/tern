//! Tern Passwords: saved logins in an encrypted vault.
//!
//! The master password is never stored. The vault file only holds a random salt, a nonce and
//! ciphertext: the key comes from PBKDF2-HMAC-SHA256, the data is sealed with AES-256-GCM.
//! Forgetting the master password therefore means resetting the vault, which deletes every login.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Security::Cryptography::{
    BCryptCloseAlgorithmProvider, BCryptDecrypt, BCryptDeriveKeyPBKDF2, BCryptDestroyKey, BCryptEncrypt,
    BCryptGenRandom, BCryptGenerateSymmetricKey, BCryptOpenAlgorithmProvider, BCryptSetProperty,
    BCRYPT_AES_ALGORITHM, BCRYPT_ALG_HANDLE_HMAC_FLAG, BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO,
    BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION, BCRYPT_CHAINING_MODE, BCRYPT_SHA256_ALGORITHM,
    BCRYPT_USE_SYSTEM_PREFERRED_RNG,
};

const ITERATIONS: u64 = 150_000;
const KEY_LEN: usize = 32;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;
/// Shortest master password the vault accepts.
pub const MIN_MASTER: usize = 8;

const ERR_CRYPTO: &str = "The Windows password encryptor is not available.";
const ERR_DAMAGED: &str = "The vault file is damaged.";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    /// Website host, lower case, without "www.".
    pub site: String,
    pub username: String,
    pub password: String,
}

/// The vault as it lives in memory. `key` is `None` while it is locked.
#[derive(Debug, Default)]
pub struct Passwords {
    key: Option<[u8; KEY_LEN]>,
    salt: [u8; SALT_LEN],
    iterations: u64,
    entries: Vec<Entry>,
}

#[derive(Debug, Serialize, Deserialize)]
struct VaultFile {
    version: u32,
    iterations: u64,
    salt: String,
    nonce: String,
    ciphertext: String,
    tag: String,
}

pub fn vault_path(dir: &Path) -> PathBuf {
    dir.join("passwords.json")
}

/// True if a vault was created before (locked or not).
pub fn exists(dir: &Path) -> bool {
    vault_path(dir).exists()
}

impl Passwords {
    pub fn unlocked(&self) -> bool {
        self.key.is_some()
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// First start: makes a new, empty vault with this master password.
    pub fn create(dir: &Path, master: &str) -> Result<Self, String> {
        if master.chars().count() < MIN_MASTER {
            return Err(format!("Use at least {MIN_MASTER} characters for the master password."));
        }
        let mut salt = [0u8; SALT_LEN];
        random_bytes(&mut salt)?;
        let key = derive_key(master, &salt, ITERATIONS)?;
        let vault = Self { key: Some(key), salt, iterations: ITERATIONS, entries: Vec::new() };
        vault.save(dir)?;
        Ok(vault)
    }

    /// Opens the vault. A wrong master password fails the GCM check and changes nothing.
    pub fn unlock(dir: &Path, master: &str) -> Result<Self, String> {
        let text = fs::read_to_string(vault_path(dir)).map_err(|_| "There is no saved vault.".to_string())?;
        let file: VaultFile = serde_json::from_str(&text).map_err(|_| ERR_DAMAGED.to_string())?;
        if file.version != 1 {
            return Err("The vault file was written by a newer Tern.".into());
        }
        let salt: [u8; SALT_LEN] = hex_decode(&file.salt)
            .and_then(|bytes| bytes.try_into().ok())
            .ok_or(ERR_DAMAGED)?;
        let nonce = hex_decode(&file.nonce).ok_or(ERR_DAMAGED)?;
        let cipher = hex_decode(&file.ciphertext).ok_or(ERR_DAMAGED)?;
        let mut tag: [u8; TAG_LEN] = hex_decode(&file.tag)
            .and_then(|bytes| bytes.try_into().ok())
            .ok_or(ERR_DAMAGED)?;
        let iterations = file.iterations.clamp(1_000, 10_000_000);
        let key = derive_key(master, &salt, iterations)?;
        let plain = gcm(&key, &nonce, &cipher, &mut tag, false)?;
        let entries: Vec<Entry> = serde_json::from_slice(&plain).map_err(|_| "Wrong master password.".to_string())?;
        Ok(Self { key: Some(key), salt, iterations, entries })
    }

    /// Writes the encrypted vault (new random nonce on every save).
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        let key = self.key.ok_or("The vault is locked.")?;
        let plain = serde_json::to_vec(&self.entries).map_err(|err| err.to_string())?;
        let mut nonce = [0u8; NONCE_LEN];
        random_bytes(&mut nonce)?;
        let mut tag = [0u8; TAG_LEN];
        let cipher = gcm(&key, &nonce, &plain, &mut tag, true)?;
        let file = VaultFile {
            version: 1,
            iterations: self.iterations,
            salt: hex_encode(&self.salt),
            nonce: hex_encode(&nonce),
            ciphertext: hex_encode(&cipher),
            tag: hex_encode(&tag),
        };
        let text = serde_json::to_string_pretty(&file).map_err(|err| err.to_string())?;
        fs::create_dir_all(dir).map_err(|err| err.to_string())?;
        let dest = vault_path(dir);
        let temp = dest.with_extension("tmp");
        fs::write(&temp, text)
            .and_then(|_| fs::rename(&temp, &dest))
            .map_err(|err| format!("Could not write the vault: {err}"))
    }

    /// Saves one login. A login for the same site and name is replaced.
    pub fn add(&mut self, dir: &Path, site: &str, username: &str, password: &str) -> Result<(), String> {
        let site = site_of(site);
        if site.is_empty() {
            return Err("Enter the website, for example github.com.".into());
        }
        if password.is_empty() {
            return Err("Enter the password to save.".into());
        }
        let username = username.trim().to_string();
        self.entries.retain(|entry| !(entry.site == site && entry.username == username));
        self.entries.push(Entry { site, username, password: password.to_string() });
        self.entries.sort_by(|a, b| a.site.cmp(&b.site).then(a.username.cmp(&b.username)));
        self.save(dir)
    }

    /// True if the login was new or the password changed, false if it was already saved.
    pub fn remember(&mut self, dir: &Path, site: &str, username: &str, password: &str) -> Result<bool, String> {
        let site = site_of(site);
        let username = username.trim().to_string();
        if site.is_empty() || password.is_empty() {
            return Ok(false);
        }
        if let Some(entry) = self.entries.iter().find(|entry| entry.site == site && entry.username == username) {
            if entry.password == password {
                return Ok(false);
            }
        }
        self.add(dir, &site, &username, password)?;
        Ok(true)
    }

    pub fn remove(&mut self, dir: &Path, index: usize) -> Result<(), String> {
        if index >= self.entries.len() {
            return Err("That login is not in the vault.".into());
        }
        self.entries.remove(index);
        self.save(dir)
    }

    /// A saved login for this page host, if there is one.
    pub fn find(&self, host: &str) -> Option<&Entry> {
        let host = host.trim().to_ascii_lowercase();
        let host = host.strip_prefix("www.").unwrap_or(&host);
        self.entries
            .iter()
            .find(|entry| host == entry.site || host.ends_with(&format!(".{}", entry.site)))
    }
}

/// Deletes the vault for good. Every saved login is gone with it.
pub fn reset(dir: &Path) -> Result<(), String> {
    match fs::remove_file(vault_path(dir)) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("Could not delete the vault: {err}")),
    }
}

/// "https://www.GitHub.com/login" and "GitHub.com" both become "github.com".
pub fn site_of(input: &str) -> String {
    let text = input.trim().to_ascii_lowercase();
    let rest = text.split_once("://").map_or(text.as_str(), |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or(authority);
    let host = host.split(':').next().unwrap_or("").trim_end_matches('.');
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

/// The host of a web address, in the same form as `site_of`.
pub fn host_of(url: &str) -> String {
    site_of(url)
}

fn random_bytes(bytes: &mut [u8]) -> Result<(), String> {
    let status = unsafe {
        BCryptGenRandom(std::ptr::null_mut(), bytes.as_mut_ptr(), bytes.len() as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG)
    };
    if status == 0 {
        Ok(())
    } else {
        Err(ERR_CRYPTO.into())
    }
}

fn derive_key(master: &str, salt: &[u8], iterations: u64) -> Result<[u8; KEY_LEN], String> {
    let mut key = [0u8; KEY_LEN];
    let mut algorithm = std::ptr::null_mut();
    let opened = unsafe {
        BCryptOpenAlgorithmProvider(
            &mut algorithm,
            BCRYPT_SHA256_ALGORITHM,
            std::ptr::null(),
            BCRYPT_ALG_HANDLE_HMAC_FLAG,
        ) == 0
    };
    if !opened {
        return Err(ERR_CRYPTO.into());
    }
    let status = unsafe {
        BCryptDeriveKeyPBKDF2(
            algorithm,
            master.as_ptr(),
            master.len() as u32,
            salt.as_ptr(),
            salt.len() as u32,
            iterations,
            key.as_mut_ptr(),
            key.len() as u32,
            0,
        )
    };
    unsafe { BCryptCloseAlgorithmProvider(algorithm, 0) };
    if status != 0 {
        return Err(ERR_CRYPTO.into());
    }
    Ok(key)
}

/// AES-256-GCM with no extra data. Encryption fills `tag`; decryption checks it.
fn gcm(key: &[u8; KEY_LEN], nonce: &[u8], input: &[u8], tag: &mut [u8; TAG_LEN], encrypt: bool) -> Result<Vec<u8>, String> {
    let mut output = vec![0u8; input.len()];
    let mut written = 0u32;
    let mode: Vec<u16> = "ChainingModeGCM\0".encode_utf16().collect();
    let mut algorithm = std::ptr::null_mut();
    let opened = unsafe { BCryptOpenAlgorithmProvider(&mut algorithm, BCRYPT_AES_ALGORITHM, std::ptr::null(), 0) == 0 };
    if !opened {
        return Err(ERR_CRYPTO.into());
    }
    let mut key_handle = std::ptr::null_mut();
    let ready = unsafe {
        BCryptSetProperty(
            algorithm,
            BCRYPT_CHAINING_MODE,
            mode.as_ptr() as *const u8,
            (mode.len() * 2) as u32,
            0,
        ) == 0
            && BCryptGenerateSymmetricKey(
                algorithm,
                &mut key_handle,
                std::ptr::null_mut(),
                0,
                key.as_ptr(),
                key.len() as u32,
                0,
            ) == 0
    };
    if !ready {
        unsafe { BCryptCloseAlgorithmProvider(algorithm, 0) };
        return Err(ERR_CRYPTO.into());
    }
    let mut auth: BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO = unsafe { std::mem::zeroed() };
    auth.cbSize = std::mem::size_of::<BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO>() as u32;
    auth.dwInfoVersion = BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION;
    auth.pbNonce = nonce.as_ptr() as *mut u8;
    auth.cbNonce = nonce.len() as u32;
    auth.pbTag = tag.as_mut_ptr();
    auth.cbTag = TAG_LEN as u32;
    let auth_ptr: *const std::ffi::c_void = (&raw mut auth).cast();
    let input_ptr = if input.is_empty() { std::ptr::null() } else { input.as_ptr() };
    let status = unsafe {
        if encrypt {
            BCryptEncrypt(
                key_handle,
                input_ptr,
                input.len() as u32,
                auth_ptr,
                std::ptr::null_mut(),
                0,
                output.as_mut_ptr(),
                output.len() as u32,
                &mut written,
                0,
            )
        } else {
            BCryptDecrypt(
                key_handle,
                input_ptr,
                input.len() as u32,
                auth_ptr,
                std::ptr::null_mut(),
                0,
                output.as_mut_ptr(),
                output.len() as u32,
                &mut written,
                0,
            )
        }
    };
    unsafe {
        BCryptDestroyKey(key_handle);
        BCryptCloseAlgorithmProvider(algorithm, 0);
    }
    if status != 0 {
        return Err(if encrypt { ERR_CRYPTO.into() } else { "Wrong master password.".into() });
    }
    output.truncate(written as usize);
    Ok(output)
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn hex_decode(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if bytes.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        let high = (pair[0] as char).to_digit(16)?;
        let low = (pair[1] as char).to_digit(16)?;
        out.push((high * 16 + low) as u8);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tern-passwords-{name}-{}", crate::tools::random_u64()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn vault_roundtrip_and_wrong_password() {
        let dir = temp_dir("roundtrip");
        assert!(!exists(&dir));
        assert!(Passwords::create(&dir, "short").is_err(), "short master passwords are refused");

        let mut vault = Passwords::create(&dir, "correct horse battery").unwrap();
        assert!(vault.unlocked());
        vault.add(&dir, "https://www.GitHub.com/login", "octocat", "s3cret!pass").unwrap();
        vault.add(&dir, "mail.example.org", "me@example.org", "hunter22").unwrap();
        assert!(!vault.remember(&dir, "github.com", "octocat", "s3cret!pass").unwrap(), "same login is not new");

        // Nothing readable on disk.
        let text = fs::read_to_string(vault_path(&dir)).unwrap();
        for secret in ["octocat", "s3cret!pass", "hunter22", "github.com", "correct horse"] {
            assert!(!text.contains(secret), "vault file leaks {secret}");
        }

        let opened = Passwords::unlock(&dir, "correct horse battery").unwrap();
        assert_eq!(opened.entries(), vault.entries());
        assert_eq!(opened.find("www.github.com").unwrap().username, "octocat");
        assert_eq!(opened.find("login.mail.example.org").unwrap().username, "me@example.org");
        assert!(opened.find("example.com").is_none());

        assert!(Passwords::unlock(&dir, "wrong password").is_err());
        assert!(exists(&dir), "a wrong password leaves the vault alone");

        // A remembered login replaces the old password.
        let mut opened = Passwords::unlock(&dir, "correct horse battery").unwrap();
        assert!(opened.remember(&dir, "github.com", "octocat", "new-pass-1").unwrap());
        assert_eq!(Passwords::unlock(&dir, "correct horse battery").unwrap().find("github.com").unwrap().password, "new-pass-1");
        opened.remove(&dir, 0).unwrap();
        assert_eq!(Passwords::unlock(&dir, "correct horse battery").unwrap().entries().len(), 1);

        reset(&dir).unwrap();
        assert!(!exists(&dir));
        assert!(Passwords::unlock(&dir, "correct horse battery").is_err(), "after a reset the old vault is gone");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn sites() {
        assert_eq!(site_of("https://www.GitHub.com/login?x=1"), "github.com");
        assert_eq!(site_of("  sub.Example.ORG  "), "sub.example.org");
        assert_eq!(site_of("user@site.net:8080/path"), "site.net");
        assert_eq!(site_of(""), "");
    }
}
