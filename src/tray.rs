//! The notification area's icons (OBS, Telegram, Discord and the like).
//!
//! Programs hand their icons to the window named `Shell_TrayWnd`, which is
//! the Windows taskbar. Nobody else can ask the taskbar which icons it has,
//! so this module puts a hidden window of that name in front of it, notes
//! what goes by, and passes every message on to the real taskbar, which
//! therefore still has everything when the dock is gone.

use std::cell::RefCell;
use std::ffi::c_void;
use std::rc::Rc;
use std::time::{Duration, Instant};

use windows::core::{w, Result, GUID, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, GetObjectW,
    SelectObject, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DestroyWindow, DrawIconEx,
    FindWindowExW, GetCursorPos, GetIconInfo, GetWindowThreadProcessId, IsWindow, PostMessageW,
    RegisterClassW, RegisterWindowMessageW, SendMessageTimeoutW, SendNotifyMessageW,
    SetWindowPos, DI_MASK, DI_NORMAL, EVENT_OBJECT_REORDER, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, HICON, HWND_BROADCAST, HWND_TOPMOST, ICONINFO,
    SMTO_ABORTIFHUNG, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, WM_COMMAND, WM_CONTEXTMENU,
    WM_COPYDATA, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_USER, WNDCLASSW,
    WS_CHILD, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::draw::Pixels;

const TASKBAR: PCWSTR = w!("Shell_TrayWnd");
/// What `WM_COPYDATA` to the taskbar carries when it is about an icon.
const ABOUT_AN_ICON: usize = 1;

const ADD: u32 = 0;
const MODIFY: u32 = 1;
const DELETE: u32 = 2;
const SET_VERSION: u32 = 4;

const HAS_MESSAGE: u32 = 0x01;
const HAS_ICON: u32 = 0x02;
const HAS_STATE: u32 = 0x08;
const HAS_GUID: u32 = 0x20;
const HIDDEN: u32 = 1;

/// From this version on a program wants its messages in a newer form.
const NEWER_MESSAGES: u32 = 4;
/// Sent after a click to programs that want the newer form.
const SELECTED: u32 = WM_USER;

/// Where the numbers of messages that programs agree on by name begin;
/// those are broadcast.
const BROADCASTS: u32 = 0xC000;

/// The least time between two questions to every program for its icons.
const ASK_AGAIN: Duration = Duration::from_secs(30);

/// How long the real taskbar gets to answer a message passed on to it.
const PATIENCE: u32 = 2000;

/// An icon as a program describes it to the taskbar. Handles are 32 bits
/// wide in this message whatever the program.
#[repr(C)]
struct Described {
    signature: u32,
    message: u32,
    size: u32,
    window: u32,
    id: u32,
    flags: u32,
    callback: u32,
    icon: u32,
    tip: [u16; 128],
    state: u32,
    state_mask: u32,
    info: [u16; 256],
    version: u32,
    info_title: [u16; 64],
    info_flags: u32,
    guid: GUID,
}

struct Icon {
    key: u64,
    window: HWND,
    id: u32,
    guid: Option<GUID>,
    callback: u32,
    version: u32,
    hidden: bool,
    picture: Option<Rc<Pixels>>,
}

/// An icon to show.
pub struct Shown {
    pub key: u64,
    pub picture: Rc<Pixels>,
}

struct Tray {
    hwnd: HWND,
    icons: Vec<Icon>,
    next_key: u64,
    /// Who to tell, and with which message, that the icons changed.
    tell: (HWND, u32),
    /// Says when windows change places front to back.
    watch: isize,
    /// When programs were last asked for their icons.
    asked: Instant,
}

thread_local! {
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
}

unsafe fn process_of(hwnd: HWND) -> u32 {
    let mut process = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut process));
    process
}

/// The Windows taskbar itself, as opposed to this module's stand-in.
pub unsafe fn real() -> Option<HWND> {
    let this = GetCurrentProcessId();
    let mut last = None;
    while let Ok(next) = FindWindowExW(None, last, TASKBAR, None) {
        if process_of(next) != this {
            return Some(next);
        }
        last = Some(next);
    }
    None
}

/// Starts noting the notification area's icons. `message` is posted to
/// `tell` whenever they change.
pub unsafe fn start(tell: HWND, message: u32) -> Result<()> {
    if TRAY.with_borrow(|tray| tray.is_some()) {
        return Ok(());
    }
    let instance = GetModuleHandleW(None)?;
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: instance.into(),
        lpszClassName: TASKBAR,
        ..Default::default()
    };
    RegisterClassW(&class);
    let notify = WNDCLASSW {
        lpfnWndProc: Some(plain_proc),
        hInstance: instance.into(),
        lpszClassName: w!("TrayNotifyWnd"),
        ..Default::default()
    };
    RegisterClassW(&notify);

    // Never shown: it only has to be the first window of its name.
    let hwnd = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        TASKBAR,
        PCWSTR::null(),
        WS_POPUP,
        0,
        0,
        0,
        0,
        None,
        None,
        Some(instance.into()),
        None,
    )?;
    // Some programs look for the notification area inside the taskbar.
    let _ = CreateWindowExW(
        Default::default(),
        w!("TrayNotifyWnd"),
        PCWSTR::null(),
        WS_CHILD,
        0,
        0,
        0,
        0,
        Some(hwnd),
        None,
        Some(instance.into()),
        None,
    );
    // The taskbar moves itself in front of every window now and then, and
    // an icon handed over while it is in front would be missed: so the
    // stand-in goes back in front the moment windows change places. What
    // this program does to that order itself is not reported back to it.
    let watch = SetWinEventHook(
        EVENT_OBJECT_REORDER,
        EVENT_OBJECT_REORDER,
        None,
        Some(reordered),
        0,
        0,
        WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
    );
    TRAY.set(Some(Tray {
        hwnd,
        icons: Vec::new(),
        next_key: 1,
        tell: (tell, message),
        watch: watch.0 as isize,
        asked: Instant::now(),
    }));
    stay_first();
    ask();
    Ok(())
}

/// Programs put their icons back when told that the taskbar is new, which
/// is how the ones already there are learnt.
unsafe fn ask() {
    let restarted = RegisterWindowMessageW(w!("TaskbarCreated"));
    let _ = SendNotifyMessageW(HWND_BROADCAST, restarted, WPARAM(0), LPARAM(0));
}

/// Asks programs for their icons again, the stand-in having been behind
/// the taskbar for a while and perhaps having missed some. Whoever calls
/// this will hear the question too, as every window does. Not more often
/// than once in `ASK_AGAIN`. Returns whether it asked.
pub unsafe fn catch_up() -> bool {
    let due = TRAY.with(|tray| {
        let mut tray = tray.try_borrow_mut().ok()?;
        let tray = tray.as_mut()?;
        (tray.asked.elapsed() >= ASK_AGAIN).then(|| tray.asked = Instant::now())
    });
    if due.is_some() {
        ask();
    }
    due.is_some()
}

unsafe extern "system" fn reordered(
    _watch: HWINEVENTHOOK,
    _event: u32,
    _hwnd: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    stay_first();
}

pub unsafe fn stop() {
    let tray = TRAY.with(|tray| tray.try_borrow_mut().ok().and_then(|mut tray| tray.take()));
    if let Some(tray) = tray {
        if tray.watch != 0 {
            let _ = UnhookWinEvent(HWINEVENTHOOK(tray.watch as *mut _));
        }
        let _ = DestroyWindow(tray.hwnd);
    }
}

/// Gives the stand-in the place on screen where the icons are shown, for
/// programs that ask where the taskbar is.
pub unsafe fn place(at: RECT) {
    let hwnd = TRAY.with_borrow(|tray| tray.as_ref().map(|tray| tray.hwnd));
    if let Some(hwnd) = hwnd {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            at.left,
            at.top,
            at.right - at.left,
            at.bottom - at.top,
            SWP_NOACTIVATE,
        );
    }
}

/// Puts the stand-in back in front of the real taskbar, which moves itself
/// forward now and then. Messages reach whichever is in front. Returns
/// whether it had fallen behind.
pub unsafe fn stay_first() -> bool {
    let hwnd = TRAY.with(|tray| tray.try_borrow().ok().and_then(|tray| tray.as_ref().map(|tray| tray.hwnd)));
    let Some(hwnd) = hwnd else { return false };
    let behind = FindWindowExW(None, None, TASKBAR, None).ok() != Some(hwnd);
    if behind {
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    behind
}

/// Runs `call` with the real taskbar as the first window of its name, for
/// what has to reach the taskbar without passing through the stand-in.
pub unsafe fn aside<T>(call: impl FnOnce() -> T) -> T {
    let hwnd = TRAY.with(|tray| tray.try_borrow().ok().and_then(|tray| tray.as_ref().map(|tray| tray.hwnd)));
    let (Some(hwnd), Some(real)) = (hwnd, real()) else { return call() };
    let _ = SetWindowPos(hwnd, Some(real), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    let answer = call();
    let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    answer
}

/// Forgets icons whose program went away without taking them back.
/// Returns whether any were forgotten.
pub unsafe fn tidy() -> bool {
    TRAY.with_borrow_mut(|tray| {
        let Some(tray) = tray else { return false };
        let before = tray.icons.len();
        tray.icons.retain(|icon| IsWindow(Some(icon.window)).as_bool());
        tray.icons.len() != before
    })
}

/// The icons to show, oldest first.
pub fn shown() -> Vec<Shown> {
    TRAY.with_borrow(|tray| {
        let Some(tray) = tray else { return Vec::new() };
        tray.icons
            .iter()
            .filter(|icon| !icon.hidden)
            .filter_map(|icon| Some(Shown { key: icon.key, picture: icon.picture.clone()? }))
            .collect()
    })
}

/// Tells an icon's program that the icon was clicked, the way the taskbar
/// would. `second` says that this click came right after another one on
/// the same icon, which many programs open their window on.
pub unsafe fn click(key: u64, right: bool, second: bool) {
    let found = TRAY.with_borrow(|tray| {
        let icon = tray.as_ref()?.icons.iter().find(|icon| icon.key == key)?;
        Some((icon.window, icon.id, icon.callback, icon.version))
    });
    let Some((window, id, callback, version)) = found else { return };
    let mut pointer = POINT::default();
    let _ = GetCursorPos(&mut pointer);
    // The program will want to bring its menu or window to the front.
    let _ = AllowSetForegroundWindow(process_of(window));
    let send = |what: u32| {
        let (wide, long) = match version >= NEWER_MESSAGES {
            true => (
                (pointer.x as u16 as usize) | ((pointer.y as u16 as usize) << 16),
                (what as u16 as isize) | ((id as u16 as isize) << 16),
            ),
            false => (id as usize, what as isize),
        };
        let _ = SendNotifyMessageW(window, callback, WPARAM(wide), LPARAM(long));
    };
    let (down, up, after) = match (right, second) {
        (true, _) => (WM_RBUTTONDOWN, WM_RBUTTONUP, Some(WM_CONTEXTMENU)),
        // The second click of two in quick succession.
        (false, true) => (WM_LBUTTONDBLCLK, WM_LBUTTONUP, None),
        (false, false) => (WM_LBUTTONDOWN, WM_LBUTTONUP, Some(SELECTED)),
    };
    send(down);
    send(up);
    if let Some(after) = after.filter(|_| version >= NEWER_MESSAGES) {
        send(after);
    }
}

/// An icon's pixels, at the size the program made it.
unsafe fn picture(icon: HICON) -> Option<Pixels> {
    let mut parts = ICONINFO::default();
    GetIconInfo(icon, &mut parts).ok()?;
    let mut shape = BITMAP::default();
    let sized = if parts.hbmColor.is_invalid() { parts.hbmMask } else { parts.hbmColor };
    let measured = GetObjectW(sized.into(), size_of::<BITMAP>() as i32, Some(&raw mut shape as *mut c_void));
    let _ = DeleteObject(parts.hbmColor.into());
    let _ = DeleteObject(parts.hbmMask.into());
    let side = shape.bmWidth;
    if measured == 0 || side <= 0 || side > 256 {
        return None;
    }

    let draw = |how| -> Option<Vec<u8>> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: side,
                // Negative: first row at the top.
                biHeight: -side,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let canvas = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        let paper = CreateCompatibleDC(None);
        let before = SelectObject(paper, canvas.into());
        let drawn = DrawIconEx(paper, 0, 0, icon, side, side, 0, None, how).is_ok();
        let _ = GdiFlush();
        let data = (drawn && !bits.is_null())
            .then(|| std::slice::from_raw_parts(bits as *const u8, (side * side * 4) as usize).to_vec());
        SelectObject(paper, before);
        let _ = DeleteDC(paper);
        let _ = DeleteObject(canvas.into());
        data
    };

    let mut data = draw(DI_NORMAL)?;
    if data.chunks_exact(4).all(|pixel| pixel[3] == 0) {
        // An old icon without transparency of its own: its mask, white
        // where the icon is not, says which pixels count.
        let mask = draw(DI_MASK)?;
        for (pixel, masked) in data.chunks_exact_mut(4).zip(mask.chunks_exact(4)) {
            match masked[0] == 0 {
                true => pixel[3] = 255,
                false => pixel.fill(0),
            }
        }
    }
    for pixel in data.chunks_exact_mut(4) {
        let alpha = pixel[3];
        for part in &mut pixel[..3] {
            *part = (*part).min(alpha);
        }
    }
    Some(Pixels { width: side as u32, height: side as u32, data })
}

impl Tray {
    /// Makes room for an icon nothing is known about yet. Returns where.
    fn add(&mut self, window: HWND, id: u32, guid: Option<GUID>) -> usize {
        let key = self.next_key;
        self.next_key += 1;
        self.icons.push(Icon { key, window, id, guid, callback: 0, version: 0, hidden: false, picture: None });
        self.icons.len() - 1
    }

    /// Notes what a program told the taskbar about an icon. Returns whether
    /// what is shown changed.
    unsafe fn note(&mut self, told: &Described, length: usize) -> bool {
        let has = |field: usize| length >= field;
        let guid = (told.flags & HAS_GUID != 0 && has(std::mem::offset_of!(Described, guid) + size_of::<GUID>()))
            .then_some(told.guid);
        let window = HWND(told.window as usize as *mut c_void);
        let found = self.icons.iter().position(|icon| match guid {
            Some(guid) => icon.guid == Some(guid),
            None => icon.guid.is_none() && icon.window == window && icon.id == told.id,
        });

        match told.message {
            DELETE => match found {
                Some(found) => {
                    self.icons.remove(found);
                    true
                }
                None => false,
            },
            SET_VERSION => {
                if !has(std::mem::offset_of!(Described, version) + 4) || process_of(window) == GetCurrentProcessId() {
                    return false;
                }
                // Some programs say this before the icon itself is known
                // here; it is kept for when the icon's picture arrives.
                let found = found.unwrap_or_else(|| self.add(window, told.id, guid));
                self.icons[found].version = told.version;
                false
            }
            // A change to an icon that is not known is how icons from
            // before the dock started turn up.
            ADD | MODIFY => {
                // The dock's own icon is not news to the dock.
                if process_of(window) == GetCurrentProcessId() {
                    return false;
                }
                let found = found.unwrap_or_else(|| self.add(window, told.id, guid));
                let icon = &mut self.icons[found];
                icon.window = window;
                // An icon that was there before the dock is first heard of
                // when its program changes it, long after the program said
                // which form of messages it wants. Programs fill the
                // description in once and reuse it, so it still says.
                if icon.version == 0 && has(std::mem::offset_of!(Described, version) + 4) && told.version == NEWER_MESSAGES {
                    icon.version = NEWER_MESSAGES;
                }
                if told.flags & HAS_MESSAGE != 0 {
                    icon.callback = told.callback;
                }
                if told.flags & HAS_ICON != 0 {
                    // The program may destroy its icon as soon as this
                    // message returns, so the pixels are taken now.
                    icon.picture = picture(HICON(told.icon as usize as *mut c_void)).map(Rc::new);
                }
                if told.flags & HAS_STATE != 0 && has(std::mem::offset_of!(Described, info)) && told.state_mask & HIDDEN != 0 {
                    icon.hidden = told.state & HIDDEN != 0;
                }
                true
            }
            _ => false,
        }
    }
}

unsafe extern "system" fn plain_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    DefWindowProcW(hwnd, message, wparam, lparam)
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_COPYDATA && lparam.0 != 0 {
        let sent = &*(lparam.0 as *const COPYDATASTRUCT);
        let length = sent.cbData as usize;
        if sent.dwData == ABOUT_AN_ICON
            && !sent.lpData.is_null()
            && length >= std::mem::offset_of!(Described, state)
        {
            // Shorter than the whole description when the program was built
            // for an older Windows; `note` reads only what was sent.
            let mut told: Described = std::mem::zeroed();
            std::ptr::copy_nonoverlapping(
                sent.lpData as *const u8,
                &raw mut told as *mut u8,
                length.min(size_of::<Described>()),
            );
            let tell = TRAY.with(|tray| {
                let mut tray = tray.try_borrow_mut().ok()?;
                let tray = tray.as_mut()?;
                tray.note(&told, length).then_some(tray.tell)
            });
            if let Some((window, message)) = tell {
                let _ = PostMessageW(Some(window), message, WPARAM(0), LPARAM(0));
            }
        }
    }

    // Everything sent to the taskbar by name still goes to the taskbar.
    // Messages broadcast to every window reach it by themselves.
    let for_the_taskbar =
        message == WM_COPYDATA || message == WM_COMMAND || (WM_USER..BROADCASTS).contains(&message);
    if for_the_taskbar {
        return match real() {
            Some(real) => {
                let mut answer = 0usize;
                SendMessageTimeoutW(real, message, wparam, lparam, SMTO_ABORTIFHUNG, PATIENCE, Some(&mut answer));
                LRESULT(answer as isize)
            }
            None => LRESULT((message == WM_COPYDATA) as isize),
        };
    }
    DefWindowProcW(hwnd, message, wparam, lparam)
}
