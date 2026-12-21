//! Plugins where they cannot run (iOS: no Lua `os.execute`, no programs to
//! start). The same calls as `plugins`, doing nothing: the app hides what
//! they would show.

use std::path::{Path, PathBuf};

use futures_channel::mpsc::UnboundedSender;
use serde_json::{Map, Value as Json};

const OFF: &str = "Plugins are not available on this platform.";

pub fn config_dir() -> PathBuf {
    std::env::temp_dir().join("nex")
}

pub fn start(_events: UnboundedSender<Json>) {}

pub fn reload() {}

pub fn run(_name: String, _ctx: Json, _args: Json) {}

pub fn event(_name: String, _ctx: Json, _data: Json) {}

pub fn reply(_id: u64, _answer: Json) {}

pub mod manage {
    use super::*;

    #[allow(dead_code)]
    pub struct Package<'a> {
        pub id: &'a str,
        pub repository: &'a str,
        pub entry: Option<&'a str>,
        pub archive: &'a [u8],
    }

    pub fn install(_dir: &Path, _package: &Package) -> Result<(), String> {
        Err(OFF.into())
    }

    pub fn remove(_dir: &Path, _id: &str) -> Result<(), String> {
        Err(OFF.into())
    }

    pub fn set_enabled(_dir: &Path, _id: &str, _enabled: bool) -> Result<(), String> {
        Err(OFF.into())
    }

    pub fn set_options(_dir: &Path, _id: &str, _options: Map<String, Json>) -> Result<(), String> {
        Err(OFF.into())
    }

    pub fn head_commit(_refs: &[u8]) -> Option<String> {
        None
    }
}

pub mod secret {
    pub fn exists(_service: &str) -> bool {
        false
    }

    pub fn save(_service: &str, _secret: &str, _keychain: Option<&str>) -> Result<(), String> {
        Err(super::OFF.into())
    }
}
