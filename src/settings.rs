//! The user's choices, kept in the registry under the current user.

use std::ffi::c_void;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_DWORD, REG_MULTI_SZ,
    REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_MULTI_SZ,
};

const KEY: PCWSTR = w!("Software\\BeautifulTaskbar");
const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE: PCWSTR = w!("BeautifulTaskbar");
const THEME_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");

/// Icon sizes at 100% display scale.
pub const SIZES: [(&str, f32); 3] = [("Small", 40.0), ("Medium", 52.0), ("Large", 64.0)];
/// How many times larger the icon under the pointer gets.
pub const MAGNIFY: [(&str, f32); 4] =
    [("Off", 1.0), ("Small", 1.35), ("Medium", 1.65), ("Large", 2.0)];
pub const GLASS: [&str; 3] = ["Clear", "Regular", "Tinted"];

pub struct Settings {
    pub size: usize,
    pub magnify: usize,
    pub glass: usize,
    /// The dock slides off the screen while the pointer is away.
    pub hiding: bool,
    /// The dock stands in for the Windows taskbar, which is hidden.
    pub replace: bool,
    /// What the user keeps in the dock; `None` until the first start.
    pub pins: Option<Vec<String>>,
}

impl Settings {
    pub fn load() -> Settings {
        let choice = |name: PCWSTR, count: usize, default: usize| {
            number(KEY, name).map(|value| value as usize).filter(|&value| value < count).unwrap_or(default)
        };
        Settings {
            size: choice(w!("Size"), SIZES.len(), 1),
            magnify: choice(w!("Magnify"), MAGNIFY.len(), 2),
            glass: choice(w!("Glass"), GLASS.len(), 1),
            hiding: number(KEY, w!("Hiding")) == Some(1),
            replace: number(KEY, w!("Replace")) != Some(0),
            pins: list(w!("Pins")),
        }
    }

    pub fn save(&self) {
        set_number(w!("Size"), self.size as u32);
        set_number(w!("Magnify"), self.magnify as u32);
        set_number(w!("Glass"), self.glass as u32);
        set_number(w!("Hiding"), self.hiding as u32);
        set_number(w!("Replace"), self.replace as u32);
        if let Some(pins) = &self.pins {
            set_list(w!("Pins"), pins);
        }
    }
}

/// Whether Windows is set to its light look for the taskbar and Start.
pub fn light_theme() -> bool {
    number(THEME_KEY, w!("SystemUsesLightTheme")) == Some(1)
}

/// The taskbar's own auto-hide setting from before the dock hid it, kept so
/// that it can be put back even after a crash.
pub fn taskbar_state() -> Option<u32> {
    number(KEY, w!("TaskbarState"))
}

pub fn remember_taskbar_state(state: Option<u32>) {
    match state {
        Some(state) => set_number(w!("TaskbarState"), state),
        None => unsafe {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY, w!("TaskbarState"));
        },
    }
}

pub fn autostart() -> bool {
    unsafe {
        let mut size = 0u32;
        RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE, windows::Win32::System::Registry::RRF_RT_REG_SZ, None, None, Some(&mut size))
            == ERROR_SUCCESS
    }
}

pub fn set_autostart(on: bool) {
    unsafe {
        if !on {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE);
            return;
        }
        let Ok(program) = std::env::current_exe() else { return };
        let command: Vec<u16> =
            format!("\"{}\"", program.display()).encode_utf16().chain([0]).collect();
        let _ = RegSetKeyValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            RUN_VALUE,
            REG_SZ.0,
            Some(command.as_ptr() as *const c_void),
            (command.len() * 2) as u32,
        );
    }
}

fn number(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    unsafe {
        let mut value = 0u32;
        let mut size = size_of::<u32>() as u32;
        let read = RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            RRF_RT_REG_DWORD,
            None,
            Some(&raw mut value as *mut c_void),
            Some(&mut size),
        );
        (read == ERROR_SUCCESS).then_some(value)
    }
}

fn set_number(name: PCWSTR, value: u32) {
    unsafe {
        let _ = RegSetKeyValueW(
            HKEY_CURRENT_USER,
            KEY,
            name,
            REG_DWORD.0,
            Some(&raw const value as *const c_void),
            size_of::<u32>() as u32,
        );
    }
}

fn list(name: PCWSTR) -> Option<Vec<String>> {
    unsafe {
        let mut size = 0u32;
        let found = RegGetValueW(HKEY_CURRENT_USER, KEY, name, RRF_RT_REG_MULTI_SZ, None, None, Some(&mut size));
        if found != ERROR_SUCCESS {
            return None;
        }
        let mut text = vec![0u16; size as usize / 2 + 1];
        let read = RegGetValueW(
            HKEY_CURRENT_USER,
            KEY,
            name,
            RRF_RT_REG_MULTI_SZ,
            None,
            Some(text.as_mut_ptr() as *mut c_void),
            Some(&mut size),
        );
        if read != ERROR_SUCCESS {
            return None;
        }
        text.truncate(size as usize / 2);
        Some(
            text.split(|&unit| unit == 0)
                .filter(|entry| !entry.is_empty())
                .map(String::from_utf16_lossy)
                .collect(),
        )
    }
}

fn set_list(name: PCWSTR, entries: &[String]) {
    let mut text: Vec<u16> = Vec::new();
    for entry in entries {
        text.extend(entry.encode_utf16());
        text.push(0);
    }
    text.push(0);
    unsafe {
        let _ = RegSetKeyValueW(
            HKEY_CURRENT_USER,
            KEY,
            name,
            REG_MULTI_SZ.0,
            Some(text.as_ptr() as *const c_void),
            (text.len() * 2) as u32,
        );
    }
}
