#![cfg_attr(windows, windows_subsystem = "windows")]
#![cfg_attr(not(windows), allow(dead_code))]

#[cfg(windows)]
mod apps;
#[cfg(windows)]
mod bar;
#[cfg(windows)]
mod dock;
#[cfg(windows)]
mod draw;
mod flight;
#[cfg(windows)]
mod glass;
#[cfg(windows)]
mod language;
mod layout;
#[cfg(windows)]
mod motion;
#[cfg(windows)]
mod peek;
#[cfg(windows)]
mod prefs;
#[cfg(windows)]
mod scene;
#[cfg(windows)]
mod settings;
mod shade;
#[cfg(windows)]
mod taskbar;
#[cfg(windows)]
mod tray;

fn main() {
    #[cfg(windows)]
    if let Err(error) = dock::run() {
        dock::report_error(&error);
        std::process::exit(1);
    }
    #[cfg(not(windows))]
    eprintln!("MacOS Interface runs on Windows only");
}
