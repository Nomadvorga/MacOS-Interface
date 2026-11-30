//! Dealing with the Windows taskbar: hiding it while the dock stands in for
//! it, putting it back, and keeping the dock's strip of the screen free of
//! other windows the way the taskbar does for itself.

use std::cell::{Cell, RefCell};

use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Shell::{
    SHAppBarMessage, ABE_BOTTOM, ABE_TOP, ABM_GETSTATE, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS,
    ABM_SETSTATE, ABS_AUTOHIDE, APPBARDATA,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetWindowThreadProcessId, ShowWindow, EVENT_OBJECT_SHOW,
    SW_HIDE, SW_SHOWNOACTIVATE, WINEVENT_OUTOFCONTEXT,
};

use crate::settings;
use crate::tray;

thread_local! {
    /// The taskbar's windows while they are hidden.
    static HIDDEN: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
    static WATCH: Cell<isize> = const { Cell::new(0) };
}

fn message(hwnd: HWND) -> APPBARDATA {
    APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: hwnd, ..Default::default() }
}

/// Says something to the taskbar as a bar at the screen edge. Windows hands
/// this to the first window named like the taskbar, and when that is this
/// program's own stand-in the taskbar's answer is lost on the way, so the
/// stand-in steps behind the taskbar meanwhile.
unsafe fn ask(what: u32, data: &mut APPBARDATA) -> usize {
    tray::aside(|| SHAppBarMessage(what, data))
}

/// The taskbar on the main screen first, then those on the other screens.
unsafe fn bars() -> Vec<HWND> {
    let mut bars = Vec::new();
    // Not the dock's own stand-in of the same name.
    if let Some(main) = tray::real() {
        bars.push(main);
    }
    let mut last = None;
    while let Ok(next) = FindWindowExW(None, last, w!("Shell_SecondaryTrayWnd"), None) {
        bars.push(next);
        last = Some(next);
    }
    bars
}

unsafe fn stop_watching() {
    let watch = WATCH.replace(0);
    if watch != 0 {
        let _ = UnhookWinEvent(HWINEVENTHOOK(watch as *mut _));
    }
}

/// Explorer shows its taskbar again now and then, for instance when the
/// Start menu opens. This hides it again each time.
unsafe extern "system" fn shown(
    _watch: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    if object == 0 && HIDDEN.with_borrow(|hidden| hidden.contains(&(hwnd.0 as isize))) {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

/// Hides the Windows taskbar and frees the strip of screen it kept.
pub unsafe fn hide() {
    stop_watching();
    let bars = bars();
    if let Some(&main) = bars.first() {
        // A taskbar set to hide itself keeps no strip of the screen.
        let mut data = message(main);
        let state = ask(ABM_GETSTATE, &mut data) as u32;
        if settings::taskbar_state().is_none() {
            settings::remember_taskbar_state(Some(state));
        }
        data.lParam = LPARAM((state | ABS_AUTOHIDE) as isize);
        ask(ABM_SETSTATE, &mut data);

        let mut explorer = 0u32;
        GetWindowThreadProcessId(main, Some(&mut explorer));
        let watch = SetWinEventHook(
            EVENT_OBJECT_SHOW,
            EVENT_OBJECT_SHOW,
            None,
            Some(shown),
            explorer,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        WATCH.set(watch.0 as isize);
    }
    HIDDEN.set(bars.iter().map(|bar| bar.0 as isize).collect());
    for bar in bars {
        let _ = ShowWindow(bar, SW_HIDE);
    }
}

/// Puts the Windows taskbar back the way it was before `hide`.
pub unsafe fn show() {
    stop_watching();
    HIDDEN.set(Vec::new());
    let bars = bars();
    if let (Some(state), Some(&main)) = (settings::taskbar_state(), bars.first()) {
        let mut data = message(main);
        data.lParam = LPARAM(state as isize);
        ask(ABM_SETSTATE, &mut data);
    }
    settings::remember_taskbar_state(None);
    for bar in bars {
        let _ = ShowWindow(bar, SW_SHOWNOACTIVATE);
    }
}

/// Makes `hwnd` a bar at a screen edge, as the taskbar is. Windows then
/// tells it, with `notice`, when an app goes full screen.
pub unsafe fn join(hwnd: HWND, notice: u32) {
    let mut data = message(hwnd);
    data.uCallbackMessage = notice;
    ask(ABM_NEW, &mut data);
}

pub unsafe fn leave(hwnd: HWND) {
    ask(ABM_REMOVE, &mut message(hwnd));
}

/// Where along the bottom of the screen, or the top, a strip `wanted` could
/// go without covering another bar.
pub unsafe fn offer(hwnd: HWND, wanted: RECT, top: bool) -> RECT {
    let mut data = message(hwnd);
    data.uEdge = if top { ABE_TOP } else { ABE_BOTTOM };
    data.rc = wanted;
    ask(ABM_QUERYPOS, &mut data);
    let tall = wanted.bottom - wanted.top;
    match top {
        true => RECT { bottom: data.rc.top + tall, ..data.rc },
        false => RECT { top: data.rc.bottom - tall, ..data.rc },
    }
}

/// Keeps other windows out of `strip`.
pub unsafe fn keep(hwnd: HWND, strip: RECT, top: bool) {
    let mut data = message(hwnd);
    data.uEdge = if top { ABE_TOP } else { ABE_BOTTOM };
    data.rc = strip;
    ask(ABM_SETPOS, &mut data);
}
