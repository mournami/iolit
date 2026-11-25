//! Process-local workaround for WebKitGTK/NVIDIA Wayland explicit-sync failures.
//! See https://v2.tauri.app/develop/debug/linux-graphics/
use std::{env, ffi::OsStr, path::Path};

fn uses_wayland(backend: Option<&OsStr>, display: Option<&OsStr>) -> bool {
    match backend {
        Some(value) => value
            .to_str()
            .is_some_and(|s| s.split(',').next() == Some("wayland")),
        None => display.is_some_and(|s| !s.is_empty()),
    }
}

fn needs_workaround(nvidia: bool, wayland: bool, configured: bool) -> bool {
    nvidia && wayland && !configured
}

/// Called by main before GTK, WebKit or application worker threads start.
pub fn configure() {
    let backend = env::var_os("GDK_BACKEND");
    let display = env::var_os("WAYLAND_DISPLAY");
    let configured = [
        "__NV_DISABLE_EXPLICIT_SYNC",
        "WEBKIT_DISABLE_DMABUF_RENDERER",
        "WEBKIT_DISABLE_COMPOSITING_MODE",
        "WEBKIT_DMABUF_RENDERER_FORCE_SHM",
    ]
    .iter()
    .any(|name| env::var_os(name).is_some());
    if needs_workaround(
        Path::new("/sys/module/nvidia").is_dir(),
        uses_wayland(backend.as_deref(), display.as_deref()),
        configured,
    ) {
        // SAFETY: main calls this before creating the app or spawning threads.
        unsafe {
            env::set_var("__NV_DISABLE_EXPLICIT_SYNC", "1");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workaround_is_limited_to_unconfigured_nvidia_wayland() {
        assert!(needs_workaround(true, true, false));
        assert!(!needs_workaround(false, true, false));
        assert!(!needs_workaround(true, false, false));
        assert!(!needs_workaround(true, true, true));
    }

    #[test]
    fn explicit_x11_backend_takes_precedence_over_wayland_session() {
        let display = Some(OsStr::new("wayland-0"));
        assert!(uses_wayland(None, display));
        assert!(uses_wayland(Some(OsStr::new("wayland,x11")), display));
        assert!(!uses_wayland(Some(OsStr::new("x11")), display));
        assert!(!uses_wayland(Some(OsStr::new("x11,wayland")), display));
        assert!(!uses_wayland(None, None));
        assert!(!uses_wayland(None, Some(OsStr::new(""))));
    }
}
