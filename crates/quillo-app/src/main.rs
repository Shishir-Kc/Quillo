//! Quillo: a Notion-style notes app, written in Rust with egui (eframe),
//! dressed in Notefy's theme. See README.md for how it is put together.

// no console window next to the app
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod remind;
mod theme;

use app::Quillo;
use eframe::egui;
use std::path::PathBuf;
pub(crate) use theme::icon;

fn main() -> eframe::Result {
    // `quillo path/to/file.db` opens that database; otherwise the default one.
    let db_path = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(default_db_path);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1100.0, 720.0])
            .with_min_inner_size([400.0, 400.0])
            .with_title("Quillo"),
        ..Default::default()
    };
    eframe::run_native(
        "Quillo",
        options,
        Box::new(|cc| Ok(Box::new(Quillo::new(cc, db_path)))),
    )
}

/// Where Quillo keeps its database when no path is given:
/// Linux `~/.local/share/quillo/quillo.db` (or `$XDG_DATA_HOME/quillo`),
/// Windows `%APPDATA%\Quillo\quillo.db`,
/// macOS `~/Library/Application Support/Quillo/quillo.db`.
fn default_db_path() -> PathBuf {
    let env = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let home = env("HOME")
        .or_else(|| env("USERPROFILE"))
        .unwrap_or_default();
    let dir = if cfg!(windows) {
        env("APPDATA").unwrap_or(home).join("Quillo")
    } else if cfg!(target_os = "macos") {
        home.join("Library/Application Support/Quillo")
    } else {
        env("XDG_DATA_HOME")
            .unwrap_or_else(|| home.join(".local/share"))
            .join("quillo")
    };
    dir.join("quillo.db")
}
