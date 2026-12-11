pub mod app_update;
pub mod doctor;
pub mod engine;
pub mod health;
mod logging;
pub mod operation;
pub mod platform;
pub mod secure_dns;
pub mod selector;
pub mod service;
pub mod telegram;
pub mod updater;
pub mod vpn;
#[cfg(any(target_os = "linux", test))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub mod web;

/// Writes a small state file so that a power cut or a full disk leaves either
/// the old contents or the new, never a cut-off file: the new contents go to
/// a neighbour file first, which then replaces the old one.
pub(crate) fn write_atomic(
    path: impl AsRef<std::path::Path>,
    contents: impl AsRef<[u8]>,
) -> std::io::Result<()> {
    let path = path.as_ref();
    let mut fresh = path.as_os_str().to_owned();
    fresh.push(".new");
    let fresh = std::path::PathBuf::from(fresh);
    let result = (|| {
        use std::io::Write;
        let mut file = std::fs::File::create(&fresh)?;
        file.write_all(contents.as_ref())?;
        file.sync_all()?;
        std::fs::rename(&fresh, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&fresh);
    }
    result
}
