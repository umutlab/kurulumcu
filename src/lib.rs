//! Kurulumcu: format sonrası programları winget ya da resmi sitesinden kurar ve günceller.

#[cfg(not(windows))]
compile_error!("Kurulumcu yalnızca Windows'ta çalışır.");

pub mod catalog;
pub mod direct;
pub mod queue;
pub mod signature;
pub mod theme;
pub mod ui;
pub mod winget;
