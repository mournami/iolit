#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    zapretd::platform::windows::entry()
}
#[cfg(target_os = "linux")]
fn main() -> anyhow::Result<()> {
    match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [] => zapretd::platform::unix::entry(false),
        [arg] if arg == "--web" => zapretd::platform::unix::entry(true),
        [arg] if arg == "--cleanup" => zapretd::platform::unix::cleanup(),
        [arg] if arg == "--apply-update" => zapretd::platform::unix::apply_update(),
        _ => anyhow::bail!("usage: zapretd [--web | --cleanup | --apply-update]"),
    }
}
#[cfg(target_os = "macos")]
fn main() -> anyhow::Result<()> {
    match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [] => zapretd::platform::unix::entry(false),
        [arg] if arg == "--cleanup" => zapretd::platform::unix::cleanup(),
        [arg] if arg == "--apply-update" => zapretd::platform::unix::apply_update(),
        _ => anyhow::bail!("usage: zapretd [--cleanup | --apply-update]"),
    }
}
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn main() -> anyhow::Result<()> {
    anyhow::bail!("Платформа не поддерживается. zapretd работает на Windows, Linux и macOS.")
}
