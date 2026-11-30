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

/// The smallest and largest icon, at 100% display scale.
const ICONS: (f32, f32) = (32.0, 80.0);
/// How many times larger the icon under the pointer gets at most.
const LARGEST_SWELL: f32 = 2.2;
/// Where the magnification slider goes when magnification is switched on
/// from the menu.
pub const USUAL_MAGNIFY: f32 = 0.54;

pub struct Settings {
    /// The three sliders, each from 0 to 1.
    pub size: f32,
    /// 0 is off.
    pub magnify: f32,
    /// From clear to tinted.
    pub glass: f32,
    /// The dock slides off the screen while the pointer is away.
    pub hiding: bool,
    /// The icon of a starting app jumps.
    pub bounce: bool,
    /// Open apps have a dot under them.
    pub dots: bool,
    /// Pointing at an app with several windows shows previews of them.
    pub previews: bool,
    /// A menu bar along the top of the screen.
    pub bar: bool,
    /// The notification area's icons are shown in the menu bar.
    pub tray: bool,
    /// The dock stands in for the Windows taskbar, which is hidden.
    pub replace: bool,
    /// What the user keeps in the dock; `None` until the first start.
    pub pins: Option<Vec<String>>,
}

impl Settings {
    pub fn load() -> Settings {
        let slider = |name: PCWSTR, default: f32| {
            number(KEY, name).map_or(default, |value| (value as f32 / 1000.0).clamp(0.0, 1.0))
        };
        let on = |name: PCWSTR| number(KEY, name) != Some(0);
        Settings {
            size: slider(w!("DockSize"), 0.42),
            magnify: slider(w!("DockMagnify"), USUAL_MAGNIFY),
            glass: slider(w!("DockGlass"), 0.4),
            hiding: number(KEY, w!("Hiding")) == Some(1),
            bounce: on(w!("Bounce")),
            dots: on(w!("Dots")),
            previews: on(w!("Previews")),
            bar: on(w!("MenuBar")),
            tray: on(w!("Tray")),
            replace: on(w!("Replace")),
            pins: list(w!("Pins")),
        }
    }

    pub fn save(&self) {
        set_number(w!("DockSize"), (self.size * 1000.0).round() as u32);
        set_number(w!("DockMagnify"), (self.magnify * 1000.0).round() as u32);
        set_number(w!("DockGlass"), (self.glass * 1000.0).round() as u32);
        set_number(w!("Hiding"), self.hiding as u32);
        set_number(w!("Bounce"), self.bounce as u32);
        set_number(w!("Dots"), self.dots as u32);
        set_number(w!("Previews"), self.previews as u32);
        set_number(w!("MenuBar"), self.bar as u32);
        set_number(w!("Tray"), self.tray as u32);
        set_number(w!("Replace"), self.replace as u32);
        if let Some(pins) = &self.pins {
            set_list(w!("Pins"), pins);
        }
    }
}

impl Settings {
    /// Side of an icon at 100% display scale.
    pub fn icon(&self) -> f32 {
        (ICONS.0 + self.size * (ICONS.1 - ICONS.0)).round()
    }

    /// How many times larger the icon under the pointer gets; 1 is off.
    pub fn swell(&self) -> f32 {
        1.0 + self.magnify * (LARGEST_SWELL - 1.0)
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
