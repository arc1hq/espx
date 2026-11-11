pub mod build;
pub mod clean;
pub mod devices;
pub mod doctor;
pub mod env;
pub mod erase;
pub mod flash;
pub mod grounding;
pub mod info;
pub mod monitor;
pub mod new;
pub mod replay;
pub mod run;
pub mod setup;
pub mod uninstall;
pub mod update;

use std::path::{Path, PathBuf};

pub fn resolve_dir(dir: &str) -> PathBuf {
    let path = Path::new(dir);
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}
