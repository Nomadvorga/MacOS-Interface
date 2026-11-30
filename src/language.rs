//! The keyboard's language: which one the app in front is typing in, which
//! ones there are, and switching between them.

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Globalization::{GetLocaleInfoW, LOCALE_SISO639LANGNAME, LOCALE_SLOCALIZEDDISPLAYNAME};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardLayout, GetKeyboardLayoutList, HKL, VK_CAPITAL, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN,
    VK_SHIFT,
};
use windows::Win32::UI::Input::{
    GetRawInputData, RegisterRawInputDevices, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER,
    RIDEV_INPUTSINK, RIDEV_REMOVE, RID_INPUT, RIM_TYPEKEYBOARD,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, PostMessageW, GUITHREADINFO,
    RI_KEY_BREAK, WM_INPUTLANGCHANGEREQUEST,
};

/// Has Windows tell `hwnd`, with `WM_INPUT`, of every key pressed while
/// another app has the keyboard, or stops that. Windows says nothing when
/// the user switches the language from the keyboard, but that takes keys.
pub unsafe fn watch_keys(hwnd: HWND, on: bool) {
    // Usage page 1, usage 6: keyboards.
    let keyboards = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: 6,
        dwFlags: if on { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
        hwndTarget: if on { hwnd } else { HWND::default() },
    };
    let _ = RegisterRawInputDevices(&[keyboards], size_of::<RAWINPUTDEVICE>() as u32);
}

/// Whether this `WM_INPUT` says that one of the keys the language is
/// switched with was let go: Shift, Ctrl, Alt, the Windows key or Caps Lock.
pub unsafe fn may_have_switched(input: LPARAM) -> bool {
    let mut key = RAWINPUT::default();
    let mut size = size_of::<RAWINPUT>() as u32;
    let read = GetRawInputData(
        HRAWINPUT(input.0 as *mut _),
        RID_INPUT,
        Some(&raw mut key as *mut _),
        &mut size,
        size_of::<RAWINPUTHEADER>() as u32,
    );
    if read == u32::MAX || key.header.dwType != RIM_TYPEKEYBOARD.0 {
        return false;
    }
    let key = key.data.keyboard;
    let switches = [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN, VK_CAPITAL];
    key.Flags as u32 & RI_KEY_BREAK != 0 && switches.iter().any(|switch| switch.0 == key.VKey)
}

/// The window that has the keyboard. Each window keeps its own language,
/// and for some apps it is a window inside the one in front that counts.
pub unsafe fn typing() -> HWND {
    let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    let _ = GetGUIThreadInfo(0, &mut info);
    [info.hwndFocus, info.hwndActive].into_iter().find(|hwnd| !hwnd.is_invalid()).unwrap_or_else(|| GetForegroundWindow())
}

unsafe fn words(layout: isize, which: u32) -> String {
    let mut text = [0u16; 120];
    // The low half of a layout is its language.
    let length = GetLocaleInfoW(layout as u32 & 0xffff, which, Some(&mut text));
    String::from_utf16_lossy(&text[..(length.max(1) - 1) as usize])
}

/// The layout `window` types in, and its language as two capital letters.
pub unsafe fn of(window: HWND) -> (isize, String) {
    let mut layout = GetKeyboardLayout(GetWindowThreadProcessId(window, None)).0 as isize;
    if layout == 0 {
        layout = GetKeyboardLayout(0).0 as isize;
    }
    (layout, words(layout, LOCALE_SISO639LANGNAME).to_uppercase())
}

/// Every layout the user has, with its language's name.
pub unsafe fn all() -> Vec<(isize, String)> {
    let mut layouts = [HKL::default(); 32];
    let count = GetKeyboardLayoutList(Some(&mut layouts)).clamp(0, 32) as usize;
    layouts[..count]
        .iter()
        .map(|layout| (layout.0 as isize, words(layout.0 as isize, LOCALE_SLOCALIZEDDISPLAYNAME)))
        .collect()
}

/// Asks `window` to type in `layout` from now on.
pub unsafe fn switch(window: HWND, layout: isize) {
    let _ = PostMessageW(Some(window), WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(layout));
}
