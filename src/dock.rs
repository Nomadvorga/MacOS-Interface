//! The dock's window, its tray icon and its menu. The window holds no
//! pixels of its own: the compositor shows the glass in it, and the program
//! sleeps until Windows has something to tell it.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;

use windows::core::{w, Interface, Result, BOOL};
use windows::Win32::Foundation::{
    GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_HOSTBACKDROPBRUSH};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT,
};
use windows::Win32::UI::HiDpi::{
    GetDpiForMonitor, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, LoadCursorW, LoadIconW, PostMessageW,
    PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, SetWindowPos,
    TrackPopupMenu, HWND_TOPMOST, IDC_ARROW, IDI_APPLICATION, MA_NOACTIVATE, MF_STRING, MSG,
    SWP_NOACTIVATE, SWP_SHOWWINDOW, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP,
    WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_NULL,
    WM_RBUTTONUP, WM_SETTINGCHANGE, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::UI::Composition::Compositor;

use crate::glass::Glass;
use crate::layout::{self, Area};

const WM_TRAY: u32 = WM_APP + 1;
const TRAY_ID: u32 = 1;
const CMD_QUIT: usize = 1;
const ERROR_FILE: &str = "beautiful-taskbar-error.txt";

/// Until the dock lists real apps it is as wide as this many icons.
const ICONS: usize = 8;

thread_local! {
    static GLASS: RefCell<Option<Glass>> = const { RefCell::new(None) };
    /// The message Explorer sends when it starts again and has lost our
    /// tray icon.
    static SHELL_RESTARTED: Cell<u32> = const { Cell::new(0) };
}

pub fn run() -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // One dock per desktop. The handle is kept until the process ends,
        // which releases the name.
        let _running = CreateMutexW(None, false, w!("Local\\BeautifulTaskbarRunning"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return Ok(());
        }

        // The compositor needs a dispatcher queue on its thread.
        let _queue = CreateDispatcherQueueController(DispatcherQueueOptions {
            dwSize: size_of::<DispatcherQueueOptions>() as u32,
            threadType: DQTYPE_THREAD_CURRENT,
            apartmentType: DQTAT_COM_NONE,
        })?;

        let instance = GetModuleHandleW(None)?;
        let class_name = w!("BeautifulTaskbar");
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&class);
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            class_name,
            w!("Beautiful Taskbar"),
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
        show_what_is_behind(hwnd);

        let compositor = Compositor::new()?;
        let target = compositor
            .cast::<ICompositorDesktopInterop>()?
            .CreateDesktopWindowTarget(hwnd, false)?;
        let glass = Glass::new(&compositor)?;
        target.SetRoot(glass.visual())?;
        GLASS.set(Some(glass));

        place(hwnd);
        SHELL_RESTARTED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        add_tray_icon(hwnd);

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
        }
        GLASS.set(None);
    }
    Ok(())
}

/// Leaves the reason the dock could not start in a text file next to the
/// program, which has no console to print to.
pub fn report_error(error: &windows::core::Error) {
    if let Ok(program) = std::env::current_exe() {
        let _ = std::fs::write(program.with_file_name(ERROR_FILE), format!("{error:?}\n"));
    }
}

/// Lets the compositor show this window the screen behind it.
unsafe fn show_what_is_behind(hwnd: HWND) {
    let on = BOOL::from(true);
    let asked = DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_HOSTBACKDROPBRUSH,
        &raw const on as *const c_void,
        size_of::<BOOL>() as u32,
    );
    if asked.is_ok() {
        return;
    }

    // Windows 10 does not know that attribute and wants this older,
    // undocumented call instead.
    #[repr(C)]
    struct Accent {
        state: u32,
        flags: u32,
        colour: u32,
        animation: u32,
    }
    #[repr(C)]
    struct Attribute {
        kind: u32,
        data: *mut c_void,
        size: usize,
    }
    const ACCENT_POLICY: u32 = 19;
    const HOST_BACKDROP: u32 = 5;
    windows_link::link!("user32.dll" "system" fn SetWindowCompositionAttribute(hwnd: HWND, attribute: *const Attribute) -> BOOL);

    let mut accent = Accent { state: HOST_BACKDROP, flags: 0, colour: 0, animation: 0 };
    let attribute = Attribute {
        kind: ACCENT_POLICY,
        data: &raw mut accent as *mut c_void,
        size: size_of::<Accent>(),
    };
    let _ = SetWindowCompositionAttribute(hwnd, &attribute);
}

/// Puts the dock at the bottom of the main screen's free area and sizes the
/// glass to match.
unsafe fn place(hwnd: HWND) {
    let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    if !GetMonitorInfoW(monitor, &mut info).as_bool() {
        return;
    }
    let (mut dpi, mut dpi_down) = (96, 96);
    let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_down);
    let scale = dpi as f32 / 96.0;

    let free = info.rcWork;
    let area = Area { left: free.left, top: free.top, right: free.right, bottom: free.bottom };
    let dock = layout::dock(area, scale, ICONS);
    GLASS.with_borrow(|glass| {
        if let Some(glass) = glass {
            let _ = glass.fit(&dock, scale);
        }
    });
    let _ = SetWindowPos(
        hwnd,
        Some(HWND_TOPMOST),
        dock.x,
        dock.y,
        dock.width,
        dock.height,
        SWP_NOACTIVATE | SWP_SHOWWINDOW,
    );
}

fn tray_icon(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ID,
        ..Default::default()
    }
}

unsafe fn add_tray_icon(hwnd: HWND) {
    let mut data = tray_icon(hwnd);
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    data.uCallbackMessage = WM_TRAY;
    data.hIcon = LoadIconW(None, IDI_APPLICATION).unwrap_or_default();
    for (slot, unit) in data.szTip.iter_mut().zip("Beautiful Taskbar".encode_utf16()) {
        *slot = unit;
    }
    let _ = Shell_NotifyIconW(NIM_ADD, &data);
}

unsafe fn show_menu(hwnd: HWND) {
    let Ok(menu) = CreatePopupMenu() else { return };
    let _ = AppendMenuW(menu, MF_STRING, CMD_QUIT, w!("Quit Beautiful Taskbar"));

    let mut cursor = POINT::default();
    let _ = GetCursorPos(&mut cursor);
    // Without this the menu does not close when the user clicks elsewhere.
    let _ = SetForegroundWindow(hwnd);
    let command = TrackPopupMenu(
        menu,
        TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
        cursor.x,
        cursor.y,
        None,
        hwnd,
        None,
    );
    let _ = DestroyMenu(menu);
    let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));

    if command.0 as usize == CMD_QUIT {
        let _ = DestroyWindow(hwnd);
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_TRAY => {
            let event = lparam.0 as u32;
            if event == WM_RBUTTONUP || event == WM_LBUTTONUP {
                show_menu(hwnd);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            show_menu(hwnd);
            LRESULT(0)
        }
        // A click on the dock must not take the keyboard from the app in use.
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE | WM_DPICHANGED => {
            place(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = Shell_NotifyIconW(NIM_DELETE, &tray_icon(hwnd));
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ if message == SHELL_RESTARTED.get() && message != 0 => {
            add_tray_icon(hwnd);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}
