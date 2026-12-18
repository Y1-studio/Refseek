use crate::util::*;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub lan: bool,
    pub lan_address: String,
    pub public_url: String,
    pub port: u16,
    pub published: Vec<String>,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            lan: false,
            lan_address: String::new(),
            public_url: String::new(),
            port: 8099,
            published: vec![],
        }
    }
}
impl Config {
    pub fn lan_ip(&self) -> Res<std::net::Ipv4Addr> {
        let ip = self
            .lan_address
            .parse::<std::net::Ipv4Addr>()
            .map_err(|_| "Select this PC's private LAN IPv4 address".to_string())?;
        if !ip.is_private() {
            return Err("LAN mode requires a private IPv4 address".into());
        }
        Ok(ip)
    }
    pub fn origin(&self) -> Res<String> {
        if self.lan {
            Ok(format!("https://{}:{}", self.lan_ip()?, self.port))
        } else {
            Ok(format!("https://{}", self.host()?))
        }
    }
    pub fn load(home: &Path) -> Self {
        read_json(&home.join("data/server/config.json")).unwrap_or_default()
    }
    pub fn save(&self, home: &Path) -> Res<()> {
        save_json(&home.join("data/server/config.json"), self)
    }
    pub fn host(&self) -> Res<String> {
        let url = url::Url::parse(self.public_url.trim())
            .map_err(|_| "Enter the existing public HTTPS hostname".to_string())?;
        let host = url
            .host_str()
            .ok_or("Enter a public HTTPS hostname")?
            .to_ascii_lowercase();
        if url.scheme() != "https"
            || !url.username().is_empty()
            || url.password().is_some()
            || url.port_or_known_default() != Some(443)
            || !matches!(url.path(), "" | "/")
            || url.query().is_some()
            || url.fragment().is_some()
            || host.len() > 253
            || !host.contains('.')
            || host.parse::<std::net::IpAddr>().is_ok()
            || host.ends_with(".local")
            || host.split('.').any(|label| {
                label.is_empty()
                    || label.len() > 63
                    || label.starts_with('-')
                    || label.ends_with('-')
                    || !label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        {
            return Err(
                "Use the public HTTPS hostname without a path, credentials or custom port".into(),
            );
        }
        Ok(host)
    }
    pub fn validate(&self, indexed: &[PathBuf], private: &[PathBuf]) -> Res<Vec<PathBuf>> {
        if self.lan {
            self.lan_ip()?;
        } else {
            self.host()?;
        }
        if self.port < 1024 {
            return Err("Choose an origin port from 1024 to 65535".into());
        }
        if self.published.is_empty() || self.published.len() > 64 {
            return Err("Select 1–64 indexed folders to publish".into());
        }
        let mut roots: Vec<PathBuf> = vec![];
        for path in &self.published {
            let stored = PathBuf::from(path);
            let resolved = canonical(&stored)?;
            if crate::server_paths::identity(&stored) != crate::server_paths::identity(&resolved) {
                return Err("Published folders must retain their canonical path; links cannot redirect a grant".into());
            }
            if !indexed.iter().any(|p| {
                crate::server_paths::identity(p) == crate::server_paths::identity(&resolved)
            }) {
                return Err("Select published folders from the current indexed folder tree".into());
            }
            if private
                .iter()
                .any(|p| under(p, &resolved) || under(&resolved, p))
            {
                return Err(
                    "Application, model, account and index data cannot be published".into(),
                );
            }
            roots.push(resolved);
        }
        Ok(roots)
    }
}
pub fn effective(published: &[PathBuf], user: &crate::server_accounts::User) -> Res<Vec<PathBuf>> {
    let mut roots: Vec<PathBuf> = vec![];
    for published in published {
        crate::server_paths::no_links(published)?;
        if canonical(published)
            .map(|p| key(&p) != key(published))
            .unwrap_or(true)
        {
            return Err(
                "Published folder identity changed; restart after checking its location".into(),
            );
        }
        for grant in &user.folders {
            let grant = PathBuf::from(grant);
            crate::server_paths::no_links(&grant)?;
            let resolved = canonical(&grant)?;
            if crate::server_paths::identity(&resolved) != crate::server_paths::identity(&grant) {
                continue;
            }
            let value = if under(published, &resolved) {
                published.clone()
            } else if under(&resolved, published) {
                resolved
            } else {
                continue;
            };
            if !roots.iter().any(|p| key(p) == key(&value)) {
                roots.push(value);
            }
        }
    }
    Ok(roots)
}
