pub mod app_update;
#[cfg(feature = "network")]
mod browser_tls;
pub mod bundle;
pub mod codes;
pub mod compiler;
pub mod composite;
pub mod doctor;
pub mod doctor_linux;
pub mod doctor_macos;
pub mod ipc;
pub mod nfqws;
#[cfg(feature = "network")]
pub mod probe;
pub mod redact;
pub mod repository;
pub mod rotation;
pub mod strategy;
pub mod targets;
pub mod youtube_ws;

pub mod api;
pub use api::*;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// macOS service socket, data folder and control group: members of `admin`
/// may connect, as on Linux the `iolit` group.
pub const MAC_SOCKET: &str = "/var/run/iolit/iolit.sock";
pub const MAC_DATA: &str = "/Library/Application Support/Iolit";
pub const MAC_GROUP: &str = "admin";
/// Linux service socket. The service creates the folder `root:iolit 0750` and
/// the socket `0660`, so members of the `iolit` group may connect.
pub const LINUX_SOCKET: &str = "/run/iolit/iolit.sock";
/// Linux data folder: settings, strategy, user domains, engine log.
pub const LINUX_DATA: &str = "/var/lib/iolit";
/// The AppImage the Linux service downloaded for an AppImage window, with
/// its signed manifest: written by root only, readable by everyone.
pub const LINUX_APPIMAGE_DIR: &str = "/var/cache/iolit";
/// Downloaded strategy bundles on Linux and macOS: written by root only and
/// readable by the engine, which drops root. Linux keeps them with the
/// downloaded AppImage, which uninstalling removes; macOS in the program
/// folder, as Windows does.
pub const LINUX_BUNDLES: &str = "/var/cache/iolit/bundles";
pub const MAC_BUNDLES: &str = "/Library/Iolit/bundles";
/// The Mac app update the service downloaded, with its signed manifest:
/// written by root only, readable by the window, which replaces its own app
/// with it.
pub const MAC_UPDATES: &str = "/Library/Caches/Iolit";
/// Group whose members may control the Linux service without sudo.
pub const LINUX_GROUP: &str = "iolit";
/// This platform's service socket, data folder and control group.
#[cfg(target_os = "macos")]
pub const UNIX_SOCKET: &str = MAC_SOCKET;
#[cfg(target_os = "macos")]
pub const UNIX_DATA: &str = MAC_DATA;
#[cfg(target_os = "macos")]
pub const UNIX_GROUP: &str = MAC_GROUP;
#[cfg(target_os = "macos")]
pub const UNIX_BUNDLES: &str = MAC_BUNDLES;
#[cfg(target_os = "macos")]
pub const UNIX_PLATFORM: &str = "macos";
#[cfg(not(target_os = "macos"))]
pub const UNIX_SOCKET: &str = LINUX_SOCKET;
#[cfg(not(target_os = "macos"))]
pub const UNIX_DATA: &str = LINUX_DATA;
#[cfg(not(target_os = "macos"))]
pub const UNIX_GROUP: &str = LINUX_GROUP;
#[cfg(not(target_os = "macos"))]
pub const UNIX_BUNDLES: &str = LINUX_BUNDLES;
/// Entware runs from a writable /opt on routers with a read-only root.
/// Only the service init script and its matching CLI opt into this layout.
pub fn entware() -> bool {
    cfg!(target_os = "linux")
        && std::env::var_os("IOLIT_ENTWARE").as_deref() == Some(std::ffi::OsStr::new("1"))
}

pub fn unix_data() -> &'static str {
    if entware() {
        "/opt/etc/iolit"
    } else {
        UNIX_DATA
    }
}

pub fn unix_socket() -> &'static str {
    if entware() {
        "/opt/var/run/iolit/iolit.sock"
    } else {
        UNIX_SOCKET
    }
}

/// The top folder of this platform's strategy bundle.
#[cfg(not(target_os = "macos"))]
pub const UNIX_PLATFORM: &str = "linux";
/// Router web interface (`zapretd --web`): its port and, in the data folder,
/// the file with the access token.
pub const WEB_PORT: u16 = 8089;
pub const WEB_TOKEN: &str = "web-token";
pub const WINDOWS_PIPE: &str = r"\\.\pipe\ZapretDesktop.Control.v1";

/// Data folder of a Windows installation inside `program_data`. `install` is
/// the folder that holds the app; the service runs from `install\runtime`.
/// Installations made under the old name keep `ZapretDesktop`, new ones use
/// `Iolit`. The choice follows the admin-only install path, never what exists
/// in ProgramData, where standard users may create folders. The installer
/// (`zsetup::payload::data_dir`) makes the same choice.
pub fn windows_data_dir(
    program_data: &std::path::Path,
    install: &std::path::Path,
) -> std::path::PathBuf {
    let old = install
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("Zapret Desktop"));
    program_data.join(if old { "ZapretDesktop" } else { "Iolit" })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    #[test]
    fn windows_data_folder_follows_the_install_folder() {
        let data = Path::new("data");
        let dir = |install: &str| super::windows_data_dir(data, Path::new(install));
        assert_eq!(dir("files/Zapret Desktop"), data.join("ZapretDesktop"));
        assert_eq!(dir("files/zapret desktop"), data.join("ZapretDesktop"));
        assert_eq!(dir("files/Iolit"), data.join("Iolit"));
        assert_eq!(dir("files/Zapret Desktop Other"), data.join("Iolit"));
    }
}
