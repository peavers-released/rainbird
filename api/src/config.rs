//! What the process needs before it can start: where its data lives, the
//! port, and the settings the environment pins (settings.rs). Everything else
//! is set from the app's Settings pages.

use std::path::PathBuf;

use anyhow::Context;

use crate::settings::Env;

pub(crate) struct Config {
    /// Where the database (`rainbird.db`) lives, from `DATA_DIR`. The
    /// `settings.json`, `profiles.json` and `restrictions.json` kept there
    /// before it are copied in once. Before `DATA_DIR`, `PROFILES_FILE` named
    /// the profiles file; its folder is still used when `DATA_DIR` is not set.
    pub(crate) data_dir: PathBuf,
    pub(crate) env: Env,
    pub(crate) port: u16,
}

impl Config {
    pub(crate) fn from_env() -> anyhow::Result<Self> {
        let set = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
        let data_dir = match (set("DATA_DIR"), set("PROFILES_FILE")) {
            (Some(dir), _) => PathBuf::from(dir.trim()),
            (None, Some(file)) => PathBuf::from(file.trim())
                .parent()
                .map(PathBuf::from)
                .unwrap_or_default(),
            (None, None) => PathBuf::from("data"),
        };
        let data_dir = if data_dir.as_os_str().is_empty() {
            PathBuf::from(".")
        } else {
            data_dir
        };
        std::fs::create_dir_all(&data_dir)
            .with_context(|| format!("cannot make the data directory {}", data_dir.display()))?;
        let port = match set("PORT") {
            Some(p) => p.trim().parse().context("PORT is not a port number")?,
            None => 8080,
        };
        Ok(Self {
            data_dir,
            env: Env::read()?,
            port,
        })
    }
}
