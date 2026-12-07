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
