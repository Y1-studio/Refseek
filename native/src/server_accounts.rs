//! Rust implementation of the existing Browser account database and verifier format.
use crate::util::*;
use hmac::{Hmac, Mac};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};
use subtle::ConstantTimeEq;
#[link(name = "bcrypt")]
unsafe extern "system" {
    fn BCryptGenRandom(handle: *mut std::ffi::c_void, buffer: *mut u8, len: u32, flags: u32)
    -> i32;
}
pub fn random<const N: usize>() -> Res<[u8; N]> {
    let mut out = [0; N];
    if unsafe { BCryptGenRandom(std::ptr::null_mut(), out.as_mut_ptr(), N as u32, 2) } < 0 {
        return Err("Secure random generation failed".into());
    }
    Ok(out)
}
pub fn token() -> Res<String> {
    use base64::Engine as _;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random::<32>()?))
}
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
#[derive(Clone)]
pub struct Accounts {
    pub root: PathBuf,
    key: [u8; 32],
    auth_notifier: Arc<Mutex<Option<Arc<dyn Fn() + Send + Sync>>>>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct User {
    pub username: String,
    pub owner: bool,
    pub folders: Vec<String>,
    #[serde(default)]
    pub access: Access,
}
#[derive(Clone)]
pub struct Session {
    pub user: User,
    pub csrf: String,
    pub stage: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Access { pub kind:String, pub parent:Option<String>, pub enabled:bool, pub registration_open:bool, pub member_limit:u32 }
impl Default for Access { fn default()->Self {Self{kind:"regular".into(),parent:None,enabled:true,registration_open:true,member_limit:500}} }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GrantGroup {
    #[default]
    Normal,
    Admin,
}

impl GrantGroup {
    pub const ALL: [Self; 2] = [Self::Normal, Self::Admin];

    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Admin => "Admin",
        }
    }

    pub fn includes(self, user: &User) -> bool {
        user.access.kind == "regular" && match self {
            Self::Normal => !user.owner,
            Self::Admin => user.owner,
        }
    }
}

fn username(name: &str) -> Res<String> {
    if name.is_empty()
        || name.len() > 64
        || !name.as_bytes()[0].is_ascii_alphanumeric()
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
    {
        return Err("Use 1–64 letters, numbers, dots, dashes or underscores".into());
    }
    Ok(name.to_ascii_lowercase())
}
fn verifier(password: &str, salt: &[u8]) -> Res<[u8; 32]> {
    let mut out = [0; 32];
    scrypt::scrypt(
        password.as_bytes(),
        salt,
        &scrypt::Params::new(17, 8, 1, 32).map_err(err)?,
        &mut out,
    )
    .map_err(err)?;
    Ok(out)
}
impl Accounts {
    pub fn open(root: &Path) -> Res<Self> {
        std::fs::create_dir_all(root).map_err(err)?;
        crate::platform::private_acl(root)?;
        for name in [
            ".env",
            "server-session.key",
            "accounts.sqlite3",
            "accounts.sqlite3-wal",
            "accounts.sqlite3-shm",
        ] {
            let path = root.join(name);
            if path.exists() {
                crate::platform::private_acl(&path)?;
            }
        }
        let shared = if root
            .file_name()
            .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("browser"))
            && root
                .parent()
                .and_then(|p| p.file_name())
                .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("data"))
        {
            root.parent().unwrap()
        } else {
            root
        };
        let env = shared.join(".env");
        if env.exists() {
            crate::platform::private_acl(&env)?;
        }
        let key_path = root.join("server-session.key");
        let override_key = std::env::var("REFSEEK_SESSION_KEY").ok();
        let key = if env.is_file() || override_key.is_some() {
            let raw = if let Some(key) = override_key {
                format!("REFSEEK_SESSION_KEY={key}")
            } else {
                std::fs::read_to_string(&env).map_err(err)?
            };
            let value = raw
                .trim_start_matches('\u{feff}')
                .lines()
                .filter_map(|line| line.trim().split_once('='))
                .find(|(name, _)| *name == "REFSEEK_SESSION_KEY")
                .map(|(_, v)| v.trim())
                .ok_or("Account store has no session key")?;
            if value.len() != 64 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err("Invalid account session key".into());
            }
            let mut key = [0; 32];
            for (i, b) in key.iter_mut().enumerate() {
                *b = u8::from_str_radix(&value[i * 2..i * 2 + 2], 16).map_err(err)?;
            }
            key
        } else if key_path.is_file() {
            let bytes = std::fs::read(&key_path).map_err(err)?;
            bytes
                .try_into()
                .map_err(|_| "Invalid account session key".to_string())?
        } else {
            if root.join("accounts.sqlite3").exists() {
                return Err("Existing accounts require their original session key".into());
            }
            std::fs::create_dir_all(root).map_err(err)?;
            let key = random::<32>()?;
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&key_path)
                .map_err(err)?;
            use std::io::Write;
            file.write_all(&key).map_err(err)?;
            file.sync_all().map_err(err)?;
            key
        };
        let store = Self {
            root: root.into(),
            key,
            auth_notifier: Arc::new(Mutex::new(None)),
        };
        let con = store.connect()?;
        con.execute_batch("CREATE TABLE IF NOT EXISTS accounts (username TEXT PRIMARY KEY,salt BLOB NOT NULL,verifier BLOB NOT NULL,owner INTEGER NOT NULL,folders TEXT NOT NULL); CREATE TABLE IF NOT EXISTS sessions (digest BLOB PRIMARY KEY,username TEXT NOT NULL REFERENCES accounts(username) ON DELETE CASCADE,csrf TEXT NOT NULL,expires INTEGER NOT NULL);").map_err(err)?;
        let migrated: bool = con.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='account_access')", [], |r|r.get(0)).map_err(err)?;
        if !migrated {
            let backup=root.join("accounts.before-multi.sqlite3");
            if !backup.exists() { con.execute("VACUUM INTO ?", [backup.to_string_lossy().as_ref()]).map_err(err)?; crate::platform::private_acl(&backup)?; }
        }
        con.execute_batch(include_str!("../resources/server/auth_schema.sql")).map_err(err)?;
        // Leave any queued legacy beta conversion for rollback. The invite model
        // keeps those accounts personal and migrates only roles already in SQLite.
        store.migrate_invites()?;
        store.migrate_invite_log()?;
        Ok(store)
    }
    pub(super) fn set_auth_notifier(&self, notify: impl Fn() + Send + Sync + 'static) {
        *self.auth_notifier.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(notify));
    }
    fn notify_authenticated(&self) {
        let notify = self.auth_notifier.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(notify) = notify {
            notify();
        }
    }
    fn connect(&self) -> Res<Connection> {
        let con = Connection::open(self.root.join("accounts.sqlite3")).map_err(err)?;
        con.busy_timeout(std::time::Duration::from_secs(3))
            .map_err(err)?;
        con.execute_batch("PRAGMA foreign_keys=ON;").map_err(err)?;
        Ok(con)
    }
    fn digest(&self, token: &str) -> Vec<u8> {
        let mut mac = Hmac::<sha2::Sha256>::new_from_slice(&self.key).expect("HMAC key");
        mac.update(token.as_bytes());
        mac.finalize().into_bytes().to_vec()
    }
}
include!("server_members.rs");

include!("account_invites.rs");
