//! What Windows knows about apps: which are open, what their icons and names
//! are, and how to start, show and close them.
//!
//! An app is named by something the shell can open: the path of a program or
//! shortcut, or `shell:AppsFolder\...` for an app from the Store. Its `key`
//! is what its open windows are recognised by.

use std::collections::HashMap;
use std::ffi::c_void;
use std::path::Path;

use windows::core::{w, Interface, BOOL, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_SUCCESS, HWND, LPARAM, MAX_PATH, SIZE, WPARAM,
};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER,
    DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ,
};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_LWIN,
};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, IEnumShellItems, IShellItem, IShellItemImageFactory, IShellLinkW,
    SHCreateItemFromParsingName, SHEmptyRecycleBinW, ShellExecuteW, ShellLink, SIGDN,
    SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, GetMenu, GetMenuItemCount, GetMenuItemInfoW, GetMenuStringW,
    GetSubMenu, IsZoomed, SendMessageTimeoutW, HMENU, MENUITEMINFOW, MFS_CHECKED, MFS_DISABLED,
    MFT_SEPARATOR, MF_BYPOSITION, MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING,
    MIIM_FTYPE, MIIM_ID, MIIM_STATE, MIIM_STRING, MIIM_SUBMENU, SMTO_ABORTIFHUNG, SW_MAXIMIZE,
    WM_INITMENUPOPUP,
    EnumChildWindows, EnumWindows, GetWindow, GetWindowLongW, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, PostMessageW, SetForegroundWindow,
    ShowWindowAsync, GWL_EXSTYLE, GW_OWNER, SC_MINIMIZE, SW_RESTORE, SW_SHOWNORMAL, WM_CLOSE,
    WM_SYSCOMMAND, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};

use crate::draw::Pixels;

pub const BIN: &str = "shell:RecycleBinFolder";
const STORE_APPS: &str = "shell:AppsFolder\\";
/// What the Start menu lists besides apps: their manuals, web pages and
/// the like, told by what they open.
const NOT_APPS: [&str; 10] = [".url", ".txt", ".html", ".htm", ".chm", ".pdf", ".rtf", ".md", ".ini", ".bat"];

/// An app with windows open, front-most window first.
pub struct Open {
    pub key: String,
    /// What to ask the shell for to start another copy.
    pub id: String,
    pub windows: Vec<HWND>,
}

/// What is known about a running process: its key and how to start it.
pub type Known = HashMap<u32, Option<(String, String)>>;

fn text(units: &[u16]) -> String {
    let end = units.iter().position(|&unit| unit == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

/// The icon the shell shows for `id`, `side` pixels square.
pub unsafe fn icon(id: &str, side: u32) -> Option<Pixels> {
    let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(id), None).ok()?;
    let bitmap = item.GetImage(SIZE { cx: side as i32, cy: side as i32 }, SIIGBF_ICONONLY).ok()?;
    let pixels = pixels(bitmap);
    let _ = DeleteObject(bitmap.into());
    pixels
}

unsafe fn pixels(bitmap: HBITMAP) -> Option<Pixels> {
    let mut shape = BITMAP::default();
    if GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some(&raw mut shape as *mut c_void)) == 0 {
        return None;
    }
    let (width, height) = (shape.bmWidth, shape.bmHeight.abs());
    if width <= 0 || height <= 0 {
        return None;
    }
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // Negative: first row at the top.
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut data = vec![0u8; (width * height * 4) as usize];
    let screen = GetDC(None);
    let rows = GetDIBits(
        screen,
        bitmap,
        0,
        height as u32,
        Some(data.as_mut_ptr() as *mut c_void),
        &mut info,
        DIB_RGB_COLORS,
    );
    ReleaseDC(None, screen);
    if rows == 0 {
        return None;
    }

    // Old icons carry no transparency at all and would come out invisible.
    let opaque = data.chunks_exact(4).all(|pixel| pixel[3] == 0);
    for pixel in data.chunks_exact_mut(4) {
        if opaque {
            pixel[3] = 255;
        }
        // A colour stronger than its alpha is not a valid pixel and would
        // glow when drawn.
        let alpha = pixel[3];
        for part in &mut pixel[..3] {
            *part = (*part).min(alpha);
        }
    }
    Some(Pixels { width: width as u32, height: height as u32, data })
}

/// The name to show for `id`.
pub unsafe fn name(id: &str) -> String {
    if id.to_lowercase().ends_with(".exe") {
        if let Some(described) = description(id) {
            return described;
        }
    }
    let shown = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(id), None)
        .and_then(|item| item.GetDisplayName(SIGDN_NORMALDISPLAY))
        .ok()
        .map(|name| {
            let shown = name.to_string().unwrap_or_default();
            CoTaskMemFree(Some(name.0 as *const c_void));
            shown
        })
        .filter(|shown| !shown.is_empty());
    let shown = shown.unwrap_or_else(|| {
        Path::new(id).file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()
    });
    let lower = shown.to_lowercase();
    match lower.ends_with(".exe") || lower.ends_with(".lnk") {
        true => shown[..shown.len() - 4].to_string(),
        false => shown,
    }
}

/// What a program calls itself, such as "Google Chrome" for chrome.exe.
unsafe fn description(program: &str) -> Option<String> {
    let path = HSTRING::from(program);
    let size = GetFileVersionInfoSizeW(&path, None);
    if size == 0 {
        return None;
    }
    let mut facts = vec![0u8; size as usize];
    GetFileVersionInfoW(&path, None, size, facts.as_mut_ptr() as *mut c_void).ok()?;

    let mut found: *mut c_void = std::ptr::null_mut();
    let mut length = 0u32;
    let facts = facts.as_ptr() as *const c_void;
    if !VerQueryValueW(facts, w!("\\VarFileInfo\\Translation"), &mut found, &mut length).as_bool()
        || length < 4
    {
        return None;
    }
    let language = *(found as *const [u16; 2]);
    let wanted = HSTRING::from(format!(
        "\\StringFileInfo\\{:04x}{:04x}\\FileDescription",
        language[0], language[1]
    ));
    if !VerQueryValueW(facts, &wanted, &mut found, &mut length).as_bool() || length == 0 {
        return None;
    }
    let described = text(std::slice::from_raw_parts(found as *const u16, length as usize));
    let described = described.trim();
    (!described.is_empty()).then(|| described.to_string())
}

/// The program a shortcut starts, if it names one.
unsafe fn target(shortcut: &str) -> Option<String> {
    let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
    link.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(shortcut), STGM_READ).ok()?;
    let mut path = [0u16; MAX_PATH as usize * 2];
    link.GetPath(&mut path, std::ptr::null_mut(), 0).ok()?;
    Some(text(&path)).filter(|path| !path.is_empty())
}

/// What the open windows of `id` are recognised by, if that can be told.
pub unsafe fn key(id: &str) -> Option<String> {
    let lower = id.to_lowercase();
    if !lower.ends_with(".lnk") {
        return Some(lower);
    }
    if let Some(program) = target(id) {
        return Some(program.to_lowercase());
    }
    // The File Explorer shortcut names a place, not a program.
    let explorer = Path::new(&lower).file_stem().is_some_and(|stem| stem == "file explorer");
    explorer.then(explorer_program).map(|program| program.to_lowercase())
}

pub fn explorer_program() -> String {
    let windows = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".to_string());
    format!("{windows}\\explorer.exe")
}

/// The apps pinned to the Windows taskbar, to start the dock off with.
pub fn taskbar_pins() -> Vec<String> {
    let Ok(roaming) = std::env::var("APPDATA") else { return Vec::new() };
    let folder = format!("{roaming}\\Microsoft\\Internet Explorer\\Quick Launch\\User Pinned\\TaskBar");
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut pins: Vec<String> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("lnk")))
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    pins.sort_by_key(|pin| pin.to_lowercase());
    pins
}

unsafe extern "system" fn collect(hwnd: HWND, list: LPARAM) -> BOOL {
    (*(list.0 as *mut Vec<HWND>)).push(hwnd);
    true.into()
}

/// Whether the taskbar would show a button for this window.
unsafe fn is_app_window(hwnd: HWND) -> bool {
    if !IsWindowVisible(hwnd).as_bool() {
        return false;
    }
    let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    let wants_button = style & WS_EX_APPWINDOW.0 != 0;
    if style & WS_EX_TOOLWINDOW.0 != 0 {
        return false;
    }
    let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| !owner.is_invalid());
    if (owned || style & WS_EX_NOACTIVATE.0 != 0) && !wants_button {
        return false;
    }
    // Store apps keep windows that exist but are not shown, and windows on
    // other desktops are hidden the same way.
    let mut cloaked = 0u32;
    let _ = DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED,
        &raw mut cloaked as *mut c_void,
        size_of::<u32>() as u32,
    );
    cloaked == 0 && GetWindowTextLengthW(hwnd) > 0
}

unsafe fn process_of(hwnd: HWND) -> u32 {
    let mut process = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut process));
    process
}

/// Whether a window is one of this program's own, such as its settings.
pub unsafe fn ours(hwnd: HWND) -> bool {
    process_of(hwnd) == GetCurrentProcessId()
}

/// The key of a process and what starts another copy of it.
unsafe fn identify(process: u32) -> Option<(String, String)> {
    let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
    let mut name = [0u16; 256];
    let mut length = name.len() as u32;
    let packaged =
        GetApplicationUserModelId(handle, &mut length, Some(PWSTR(name.as_mut_ptr()))) == ERROR_SUCCESS;
    let mut path = [0u16; 1024];
    let mut length = path.len() as u32;
    let located =
        QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut length).is_ok();
    let _ = CloseHandle(handle);

    // Store apps cannot be started by their program's path.
    let id = match (packaged, located) {
        (true, _) => format!("{STORE_APPS}{}", text(&name)),
        (false, true) => text(&path),
        (false, false) => return None,
    };
    Some((id.to_lowercase(), id))
}

unsafe extern "system" fn find_guest(hwnd: HWND, guest: LPARAM) -> BOOL {
    let guest = &mut *(guest.0 as *mut (u32, u32));
    let process = process_of(hwnd);
    if process != 0 && process != guest.0 {
        guest.1 = process;
        return false.into();
    }
    true.into()
}

/// Every app with a window the taskbar would show. `known` remembers what
/// was found out about each process, which is the slow part.
pub unsafe fn open(own: HWND, known: &mut Known) -> Vec<Open> {
    let mut all: Vec<HWND> = Vec::new();
    let _ = EnumWindows(Some(collect), LPARAM(&raw mut all as isize));

    let mut apps: Vec<Open> = Vec::new();
    let mut seen: Vec<u32> = Vec::new();
    let this = GetCurrentProcessId();
    for hwnd in all {
        if hwnd == own || !is_app_window(hwnd) {
            continue;
        }
        let mut process = process_of(hwnd);
        // The dock's own windows, such as its settings, are not apps.
        if process == this {
            continue;
        }
        let host = known.entry(process).or_insert_with(|| identify(process)).clone();
        seen.push(process);
        // Store apps live in a window owned by a host program; the app
        // itself is the process of a window inside it.
        if host.as_ref().is_some_and(|(key, _)| key.ends_with("\\applicationframehost.exe")) {
            let mut guest = (process, 0u32);
            let _ = EnumChildWindows(Some(hwnd), Some(find_guest), LPARAM(&raw mut guest as isize));
            if guest.1 == 0 {
                continue;
            }
            process = guest.1;
            seen.push(process);
        }
        let Some((key, id)) = known.entry(process).or_insert_with(|| identify(process)).clone() else {
            continue;
        };
        match apps.iter_mut().find(|app| app.key == key) {
            Some(app) => app.windows.push(hwnd),
            None => apps.push(Open { key, id, windows: vec![hwnd] }),
        }
    }
    known.retain(|process, _| seen.contains(process));
    apps
}

/// Every app the Start menu lists, by name: what it is called and what
/// the shell opens to start it.
pub unsafe fn installed() -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    let Ok(folder) = SHCreateItemFromParsingName::<_, _, IShellItem>(w!("shell:AppsFolder"), None) else {
        return found;
    };
    let Ok(list) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else { return found };
    loop {
        let mut next = [None];
        let mut fetched = 0u32;
        if list.Next(&mut next, Some(&mut fetched)).is_err() || fetched == 0 {
            break;
        }
        let Some(item) = next[0].take() else { break };
        let said = |kind: SIGDN| {
            item.GetDisplayName(kind).ok().map(|name| {
                let said = name.to_string().unwrap_or_default();
                CoTaskMemFree(Some(name.0 as *const c_void));
                said
            })
        };
        let (Some(name), Some(id)) = (said(SIGDN_NORMALDISPLAY), said(SIGDN_PARENTRELATIVEPARSING)) else { continue };
        let (lower, opens) = (name.to_lowercase(), id.to_lowercase());
        let app = !name.is_empty()
            && !id.is_empty()
            && !lower.contains("uninstall")
            && !NOT_APPS.iter().any(|kind| opens.ends_with(kind));
        if app {
            found.push((name, format!("{STORE_APPS}{id}")));
        }
    }
    found.sort_by_key(|(name, _)| name.to_lowercase());
    found.dedup_by(|one, other| one.0 == other.0);
    found
}

/// These windows as they lie on the screen, the front-most first.
pub unsafe fn stacked(windows: &[HWND]) -> Vec<HWND> {
    let mut all: Vec<HWND> = Vec::new();
    let _ = EnumWindows(Some(collect), LPARAM(&raw mut all as isize));
    all.retain(|window| windows.contains(window));
    all
}

/// What a window's title bar says.
pub unsafe fn title(hwnd: HWND) -> String {
    let mut title = [0u16; 200];
    let length = GetWindowTextW(hwnd, &mut title).max(0) as usize;
    String::from_utf16_lossy(&title[..length])
}

/// Runs a program with these arguments.
pub unsafe fn run(program: &str, arguments: &str) {
    ShellExecuteW(None, w!("open"), &HSTRING::from(program), &HSTRING::from(arguments), None, SW_SHOWNORMAL);
}

pub unsafe fn start(id: &str) {
    // A program started by its path expects to run in its own folder.
    let folder = Path::new(id)
        .parent()
        .filter(|_| id.to_lowercase().ends_with(".exe"))
        .map(|folder| HSTRING::from(folder.as_os_str()));
    let folder = folder.as_ref().map_or(PCWSTR::null(), |folder| PCWSTR(folder.as_ptr()));
    ShellExecuteW(None, w!("open"), &HSTRING::from(id), None, folder, SW_SHOWNORMAL);
}

pub unsafe fn bring_forward(hwnd: HWND) {
    if IsIconic(hwnd).as_bool() {
        let _ = ShowWindowAsync(hwnd, SW_RESTORE);
    }
    let _ = SetForegroundWindow(hwnd);
}

pub unsafe fn minimize(hwnd: HWND) {
    let _ = PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0));
}

pub unsafe fn close(hwnd: HWND) {
    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
}

/// Makes a window fill the screen, or go back to the size it had.
pub unsafe fn zoom(hwnd: HWND) {
    let _ = ShowWindowAsync(hwnd, if IsZoomed(hwnd).as_bool() { SW_RESTORE } else { SW_MAXIMIZE });
}

/// The names in a window's own menu bar, without the marks that underline
/// a letter for the keyboard. None for a window without one.
pub unsafe fn menu_titles(hwnd: HWND) -> Vec<String> {
    let menu = GetMenu(hwnd);
    if menu.is_invalid() {
        return Vec::new();
    }
    (0..GetMenuItemCount(Some(menu)).max(0))
        .map(|at| {
            let mut name = [0u16; 80];
            let length = GetMenuStringW(menu, at as u32, Some(&mut name), MF_BYPOSITION).max(0) as usize;
            String::from_utf16_lossy(&name[..length]).replace("&&", "\u{1}").replace('&', "").replace('\u{1}', "&")
        })
        .collect()
}

/// A copy of one menu of a window's menu bar, as it is right now. The
/// window's own menu belongs to its program and cannot be shown from
/// here; what is chosen from the copy is passed on with `choose`.
pub unsafe fn menu_copy(hwnd: HWND, index: usize) -> Option<HMENU> {
    let menu = GetMenu(hwnd);
    let part = GetSubMenu(menu, index as i32);
    (!part.is_invalid()).then(|| copy(part, hwnd, index, 0)).flatten()
}

unsafe fn copy(from: HMENU, hwnd: HWND, index: usize, depth: u32) -> Option<HMENU> {
    // The program brings its menu up to date, as it does before showing
    // it itself: what can be done right now, and what is ticked.
    let _ = SendMessageTimeoutW(
        hwnd,
        WM_INITMENUPOPUP,
        WPARAM(from.0 as usize),
        LPARAM(index as isize),
        SMTO_ABORTIFHUNG,
        200,
        None,
    );
    let to = CreatePopupMenu().ok()?;
    for at in 0..GetMenuItemCount(Some(from)).max(0) as u32 {
        let mut name = [0u16; 256];
        let mut item = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_FTYPE | MIIM_STATE | MIIM_ID | MIIM_SUBMENU | MIIM_STRING,
            dwTypeData: PWSTR(name.as_mut_ptr()),
            cch: name.len() as u32 - 1,
            ..Default::default()
        };
        if GetMenuItemInfoW(from, at, true, &mut item).is_err() {
            continue;
        }
        if item.fType.contains(MFT_SEPARATOR) {
            let _ = AppendMenuW(to, MF_SEPARATOR, 0, PCWSTR::null());
            continue;
        }
        let mut flags = MF_STRING;
        if item.fState.contains(MFS_DISABLED) {
            flags |= MF_GRAYED;
        }
        if item.fState.contains(MFS_CHECKED) {
            flags |= MF_CHECKED;
        }
        let name = HSTRING::from(text(&name));
        let inner = match item.hSubMenu.is_invalid() || depth >= 3 {
            true => None,
            false => copy(item.hSubMenu, hwnd, at as usize, depth + 1),
        };
        let _ = match inner {
            Some(inner) => AppendMenuW(to, flags | MF_POPUP, inner.0 as usize, &name),
            None => AppendMenuW(to, flags, item.wID as usize, &name),
        };
    }
    Some(to)
}

/// Presses these keys together in the window in front, as the user would.
pub unsafe fn press(keys: &[u16]) {
    let key = |key: u16, flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(key), dwFlags: flags, ..Default::default() } },
    };
    let down = keys.iter().map(|&code| key(code, Default::default()));
    let up = keys.iter().rev().map(|&code| key(code, KEYEVENTF_KEYUP));
    let presses: Vec<INPUT> = down.chain(up).collect();
    SendInput(&presses, size_of::<INPUT>() as i32);
}

pub unsafe fn empty_bin(owner: HWND) {
    let _ = SHEmptyRecycleBinW(Some(owner), None, 0);
}

/// Presses and lets go of the Windows key, which opens the Start menu; or,
/// with `and`, of the Windows key together with that key, as Windows+A
/// opens the quick settings.
pub unsafe fn press_windows_key(and: Option<u8>) {
    let key = |key: VIRTUAL_KEY, flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: key, dwFlags: flags, ..Default::default() } },
    };
    let mut keys = vec![key(VK_LWIN, Default::default())];
    if let Some(and) = and {
        keys.push(key(VIRTUAL_KEY(and as u16), Default::default()));
        keys.push(key(VIRTUAL_KEY(and as u16), KEYEVENTF_KEYUP));
    }
    keys.push(key(VK_LWIN, KEYEVENTF_KEYUP));
    SendInput(&keys, size_of::<INPUT>() as i32);
}
