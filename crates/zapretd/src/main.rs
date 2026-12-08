#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    zapretd::platform::windows::entry()
}
#[cfg(target_os = "linux")]
fn main() -> anyhow::Result<()> {
    match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [] => zapretd::platform::linux::entry(false),
        [arg] if arg == "--web" => zapretd::platform::linux::entry(true),
        [arg] if arg == "--cleanup" => zapretd::platform::linux::cleanup(),
        [arg] if arg == "--apply-update" => zapretd::platform::linux::apply_update(),
        _ => anyhow::bail!("usage: zapretd [--web | --cleanup | --apply-update]"),
    }
}
#[cfg(not(any(windows, target_os = "linux")))]
fn main() -> anyhow::Result<()> {
    anyhow::bail!("Платформа не поддерживается. zapretd работает на Windows и Linux.")
}
