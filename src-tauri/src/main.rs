#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#[cfg(target_os = "linux")]
mod linux_graphics;

fn main() {
    #[cfg(target_os = "linux")]
    linux_graphics::configure();
    zapret_desktop::run();
}
