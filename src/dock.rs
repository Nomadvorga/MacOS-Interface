//! The dock itself: its window, what is in it, and what the mouse does.
//!
//! The window holds no pixels of its own: the compositor shows the scene in
//! it, and the program sleeps until Windows has something to tell it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::io::Write;
use std::rc::Rc;
use std::time::{Duration, Instant};

use windows::core::{w, Interface, Result, BOOL, HSTRING, PCWSTR};
use windows::Win32::Foundation::{
    GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_HOSTBACKDROPBRUSH};
use windows::Win32::Graphics::Gdi::{
    CreateRectRgn, GetMonitorInfoW, MonitorFromPoint, SetWindowRgn, MONITORINFO,
    MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcess, SetProcessWorkingSetSize};
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT,
};
use windows::Win32::UI::HiDpi::{
    GetDpiForMonitor, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetDoubleClickTime, RegisterHotKey, ReleaseCapture, SetCapture, TrackMouseEvent, UnregisterHotKey,
    MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_WIN, TME_LEAVE, TRACKMOUSEEVENT, VK_SPACE, VK_UP,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, ABN_FULLSCREENAPP, ABN_POSCHANGED, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD,
    NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, GetWindowThreadProcessId, TranslateMessage, WM_COMMAND, WM_HOTKEY,
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, FindWindowW, GetCursorPos, GetForegroundWindow, GetMessageW, KillTimer,
    IsWindow, LoadCursorW, LoadIconW, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterShellHookWindow, RegisterWindowMessageW, SetForegroundWindow, SetTimer, SetWindowPos,
    MessageBoxW, ShowWindow, TrackPopupMenu, HMENU, IDYES, MB_ICONQUESTION, MB_TOPMOST, MB_YESNO,
    TPM_TOPALIGN, HWND_TOPMOST, IDC_ARROW, IDI_APPLICATION, MA_NOACTIVATE,
    MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING, MSG, SWP_NOACTIVATE, SW_HIDE,
    SW_SHOWNOACTIVATE, TPM_BOTTOMALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP,
    WM_CLOSE, WM_DESTROY, WM_INPUT, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_ENDSESSION, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_NULL, WM_RBUTTONUP,
    WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::UI::Composition::Compositor;

use crate::apps::{self, Known};
use crate::bar::{self, Bar, Spot};
use crate::draw::Painter;
use crate::flight::Area;
use crate::language;
use crate::launch;
use crate::mission;
use crate::motion;
use crate::peek::{self, Hit, Peek};
use crate::layout::{self, Kind, Plan, Style};
use crate::scene::{Art, Look, Piece, Scene};
use crate::prefs::{self, Change, Values};
use crate::settings::{self, Settings, USUAL_MAGNIFY};
use crate::taskbar;
use crate::tray;

const CLASS: PCWSTR = w!("MacOSInterface");
const ERROR_FILE: &str = "macos-interface-error.txt";
const WM_TRAY: u32 = WM_APP + 1;
/// Windows' notices to the dock as a bar at the screen edge.
const WM_BAR: u32 = WM_APP + 2;
/// The graphics card lost the dock's pictures.
const WM_REPAINT: u32 = WM_APP + 3;
/// The notification area's icons changed.
const WM_ICONS: u32 = WM_APP + 4;
/// Another copy of the program asks this one to show something: `SHOW_`.
const WM_SHOW: u32 = WM_APP + 5;
const SHOW_LAUNCHPAD: usize = 1;
const SHOW_MISSION: usize = 2;
/// The keys that open Launchpad from anywhere: Alt and Space, where a
/// Mac has Command and Space. And those for Mission Control: Control,
/// Windows and Up, where a Mac has Control and Up.
const KEYS_LAUNCHPAD: i32 = 1;
const KEYS_MISSION: i32 = 2;
const TRAY_ID: u32 = 1;
/// Sent when the pointer leaves the window, once asked for.
const WM_MOUSELEAVE: u32 = 0x02A3;

/// Looks again at which apps are open, a moment after something changed.
const TIMER_LOOK: usize = 1;
/// Gives up the part of the window above the dock once it has settled.
const TIMER_SETTLE: usize = 2;
/// Slides the dock away when it is set to hide.
const TIMER_TUCK: usize = 3;
/// Removes icons that have finished shrinking away.
const TIMER_CLEAR: usize = 4;
/// Hands idle memory back to Windows once the dock has been left alone.
const TIMER_REST: usize = 5;
/// Shows the previews of an app's windows once the pointer has stayed on
/// its icon, and puts them away once it has left both.
const TIMER_PEEK: usize = 6;
const TIMER_UNPEEK: usize = 7;
/// Looks at the keyboard's language shortly after a key that may have
/// switched it, and once more for apps that take their time.
const TIMER_LANGUAGE: usize = 8;
const TIMER_LANGUAGE_AGAIN: usize = 9;

const LOOK_AFTER: u32 = 150;
const LANGUAGE_AFTER: u32 = 250;
const LANGUAGE_SOON: u32 = 100;
const LANGUAGE_AGAIN: u32 = 500;
const PEEK_AFTER: u32 = 350;
const UNPEEK_AFTER: u32 = 450;
/// An app has previews when it has at least this many windows.
const PEEK_FROM: usize = 2;
const SETTLE_AFTER: u32 = 320;
const TUCK_AFTER: u32 = 700;
const CLEAR_AFTER: u32 = 400;
const REST_AFTER: u32 = 5000;
/// How long an icon may jump while its app has not opened a window.
const LONGEST_START: Duration = Duration::from_secs(9);

const CMD_OPEN: usize = 1;
const CMD_KEEP: usize = 2;
const CMD_CLOSE: usize = 3;
const CMD_EMPTY: usize = 4;
const CMD_HIDING: usize = 10;
const CMD_QUIT: usize = 13;
const CMD_TASKS: usize = 14;
const CMD_MAGNIFY: usize = 15;
const CMD_SETTINGS: usize = 16;
const CMD_ABOUT: usize = 20;
const CMD_SYSTEM: usize = 21;
const CMD_LOCK: usize = 22;
const CMD_SIGN_OUT: usize = 23;
const CMD_RESTART: usize = 24;
const CMD_SHUT_DOWN: usize = 25;
const CMD_HIDE: usize = 26;
const CMD_KEYBOARD: usize = 27;
const CMD_MISSION: usize = 28;
const CMD_NEW: usize = 30;
const CMD_CLOSE_WINDOW: usize = 31;
const CMD_UNDO: usize = 32;
const CMD_REDO: usize = 33;
const CMD_CUT: usize = 34;
const CMD_COPY: usize = 35;
const CMD_PASTE: usize = 36;
const CMD_ALL: usize = 37;
const CMD_FULL_SCREEN: usize = 38;
const CMD_MINIMIZE: usize = 39;
const CMD_ZOOM: usize = 40;
/// Keys the menus press for the user.
const KEY_CONTROL: u16 = 0x11;
const KEY_F11: u16 = 0x7A;
/// The first of the keyboard's languages in their menu.
const CMD_LANGUAGE: usize = 300;
/// How long after asking programs for their notification-area icons the
/// same call, which Explorer makes when it restarts, is taken to be the
/// dock's own.
const OWN_CALL: Duration = Duration::from_secs(3);
/// The first of an app's windows in its menu.
const CMD_WINDOW: usize = 400;
/// How far the pointer travels with the button down before an icon is
/// being moved instead of clicked, at 100% display scale.
const DRAG_FROM: f32 = 6.0;
/// The longest window title a menu shows in full.
const LONGEST_TITLE: usize = 60;
/// The mouse message's flag for the left button being down.
const LEFT_BUTTON: usize = 1;

const START_KEY: &str = "start";
const LAUNCHPAD_KEY: &str = "launchpad";
const DIVIDER_KEY: &str = "divider";
const BIN_KEY: &str = "bin";

#[derive(Clone, Copy, PartialEq)]
enum What {
    Start,
    Launchpad,
    App,
    Divider,
    Bin,
}

struct Item {
    /// What its open windows are recognised by; also names it in the scene.
    key: String,
    /// What the shell opens to start it.
    id: String,
    what: What,
    name: String,
    pinned: bool,
    /// Front-most first.
    windows: Vec<HWND>,
}

/// A menu in the menu bar, after the name of the app in front.
#[derive(Clone, Copy, PartialEq)]
enum Menu {
    /// One of the app's own, by its place in the app's menu bar.
    Own(usize),
    /// Those every app gets here, as every app on a Mac has them. The
    /// first three stand in for an app that has no menu bar of its own.
    File,
    Edit,
    View,
    Window,
}

/// An icon the user is moving along the row.
struct Drag {
    key: String,
    /// Where the button went down.
    from: f32,
    /// The pointer went far enough for this to be a move, not a click.
    moved: bool,
}

/// Things to do once the dock's state is no longer borrowed, because they
/// let Windows call back into this window.
enum Then {
    /// A menu at the pointer: above it, or below when `true`.
    Menu(HMENU, bool),
    /// A copy of one of this window's own menus, hanging from the menu
    /// bar at this place; what is chosen goes to the window.
    OwnMenu(HMENU, HWND, Option<i32>),
    /// These keys, pressed together in this window.
    Keys(HWND, Vec<u16>),
    Zoom(HWND),
    Open(String),
    Forward(HWND),
    Minimize(Vec<HWND>),
    Close(Vec<HWND>),
    StartMenu,
    Launchpad,
    MissionControl,
    /// The Windows key together with this one.
    WindowsKey(u8),
    /// A click on a notification-area icon; `true` for the right button,
    /// and `true` for the second click of a double click.
    Icon(u64, bool, bool),
    /// This window is to type in this keyboard layout.
    Language(HWND, isize),
    /// After the user says yes to the question: `shutdown` with these
    /// arguments.
    Ask(&'static str, &'static str),
    Lock,
    EmptyBin,
    Visible(bool),
    Settings(Values, bool, f32),
    Quit,
}

struct Dock {
    hwnd: HWND,
    settings: Settings,
    compositor: Compositor,
    painter: Rc<Painter>,
    scene: Scene,
    /// The menu bar along the top, when the user wants one.
    bar: Option<Bar>,
    /// The app in front, by its key, its window in front, and the menus
    /// the menu bar shows for it.
    front: Option<String>,
    front_window: HWND,
    menus: Vec<Menu>,
    /// The row of window previews, once it has been needed.
    peek: Option<Peek>,
    /// The app whose windows it shows now, by its key.
    peeking: Option<String>,
    /// Every open window in the order the dock first saw it, which is the
    /// order the previews keep however the windows are stacked.
    seen: Vec<HWND>,
    /// Where the top of the dock's window is on the screen.
    top: i32,
    /// Until then, a call for notification-area icons is the dock's own.
    own_call: Instant,
    /// The notification-area icon last clicked, and when.
    clicked: Option<(u64, Instant)>,
    plan: Plan,
    items: Vec<Item>,
    /// Kept apps: what starts each and what its windows are recognised by.
    pins: Vec<(String, Option<String>)>,
    /// Open apps that are not kept, in the order they appeared.
    guests: Vec<String>,
    known: Known,
    names: HashMap<String, String>,
    /// Apps that were clicked and have not opened a window yet.
    starting: Vec<(String, Instant)>,
    dark: bool,
    scale: f32,
    screen: RECT,
    free: RECT,
    /// The strip of screen kept free for the dock.
    kept: Option<RECT>,
    /// The pointer is on the dock.
    inside: bool,
    hovered: Option<usize>,
    pressed: Option<usize>,
    /// The dock has slid off the screen.
    tucked: bool,
    menu_open: bool,
    /// The item the open menu is about.
    menu_for: Option<String>,
    /// The windows listed in the open menu, in its order.
    menu_windows: Vec<HWND>,
    /// The keyboard layouts listed in the open menu, and the window whose
    /// language it changes.
    menu_layouts: Vec<isize>,
    typing: HWND,
    drag: Option<Drag>,
    /// A slider in the settings window is being moved.
    adjusting: bool,
    shell_changed: u32,
    shell_restarted: u32,
}

thread_local! {
    static DOCK: RefCell<Option<Dock>> = const { RefCell::new(None) };
    static SHELL_CHANGED: Cell<u32> = const { Cell::new(0) };
    static SHELL_RESTARTED: Cell<u32> = const { Cell::new(0) };
}

pub fn run() -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let arguments: Vec<String> = std::env::args().collect();
        if arguments.iter().any(|argument| argument == "--quit") {
            if let Ok(running) = FindWindowW(CLASS, None) {
                let _ = PostMessageW(Some(running), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            return Ok(());
        }
        // Asks the dock that is running to show something.
        let show = [("--launchpad", SHOW_LAUNCHPAD), ("--mission-control", SHOW_MISSION)];
        if let Some((_, what)) = show.iter().find(|(name, _)| arguments.iter().any(|argument| argument == name)) {
            if let Ok(running) = FindWindowW(CLASS, None) {
                // What it shows takes the keyboard, which only the program
                // in use may hand over.
                let mut process = 0u32;
                GetWindowThreadProcessId(running, Some(&mut process));
                let _ = AllowSetForegroundWindow(process);
                let _ = PostMessageW(Some(running), WM_SHOW, WPARAM(*what), LPARAM(0));
            }
            return Ok(());
        }
        // One dock per desktop. The handle is kept until the process ends,
        // which releases the name.
        let _running = CreateMutexW(None, false, w!("Local\\MacOSInterfaceRunning"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return Ok(());
        }
        // Whatever goes wrong, the user must not be left without a taskbar.
        std::panic::set_hook(Box::new(|panic| {
            note(&panic.to_string());
            motion::rescue();
            taskbar::show();
        }));

        // The compositor needs a dispatcher queue on its thread.
        let _queue = CreateDispatcherQueueController(DispatcherQueueOptions {
            dwSize: size_of::<DispatcherQueueOptions>() as u32,
            threadType: DQTYPE_THREAD_CURRENT,
            apartmentType: DQTAT_COM_STA,
        })?;

        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassW(&class);
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            CLASS,
            w!("MacOS Interface"),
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
        let software = arguments.iter().any(|argument| argument == "--software");
        let painter = Rc::new(Painter::new(&compositor, software)?);
        if let Err(error) = painter.tell_when_lost(hwnd, WM_REPAINT) {
            note(&format!("{error:?}"));
        }

        settings::carry_over();
        let settings = Settings::load();
        let dark = !settings::light_theme();
        let look = Look {
            dark,
            glass: settings.glass,
            scale: 1.0,
            magnify: settings.swell(),
            dots: settings.dots,
        };
        let scene = Scene::new(&compositor, painter.clone(), look)?;
        target.SetRoot(scene.visual())?;

        let shell_changed = RegisterWindowMessageW(w!("SHELLHOOK"));
        let shell_restarted = RegisterWindowMessageW(w!("TaskbarCreated"));
        SHELL_CHANGED.set(shell_changed);
        SHELL_RESTARTED.set(shell_restarted);

        let mut dock = Dock {
            hwnd,
            settings,
            compositor,
            painter,
            scene,
            bar: None,
            front: None,
            front_window: HWND::default(),
            menus: Vec::new(),
            peek: None,
            peeking: None,
            seen: Vec::new(),
            top: 0,
            own_call: Instant::now(),
            clicked: None,
            plan: layout::plan(0.0, Style { icon: 52.0, magnify: 1.0, scale: 1.0 }, &[]),
            items: Vec::new(),
            pins: Vec::new(),
            guests: Vec::new(),
            known: Known::new(),
            names: HashMap::new(),
            starting: Vec::new(),
            dark,
            scale: 1.0,
            screen: RECT::default(),
            free: RECT::default(),
            kept: None,
            inside: false,
            hovered: None,
            pressed: None,
            tucked: false,
            menu_open: false,
            menu_for: None,
            menu_windows: Vec::new(),
            menu_layouts: Vec::new(),
            typing: HWND::default(),
            drag: None,
            adjusting: false,
            shell_changed,
            shell_restarted,
        };
        dock.load_pins();
        taskbar::join(hwnd, WM_BAR);
        if dock.settings.replace {
            taskbar::hide();
        } else if settings::taskbar_state().is_some() {
            // Left hidden by a dock that did not get to put it back.
            taskbar::show();
        }
        dock.measure();
        tried(dock.scene.restyle(dock.style()));
        dock.raise_bar();
        if dock.settings.motion {
            motion::start(hwnd, dock.settings.genie);
        }
        dock.look(false);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        if dock.settings.hiding {
            SetTimer(Some(hwnd), TIMER_TUCK, TUCK_AFTER, None);
        }
        DOCK.set(Some(dock));
        SetTimer(Some(hwnd), TIMER_REST, REST_AFTER, None);

        let _ = RegisterShellHookWindow(hwnd);
        add_tray_icon(hwnd);
        if settings::keys() {
            // Fails if another program has the keys, which then keeps them.
            let _ = RegisterHotKey(Some(hwnd), KEYS_LAUNCHPAD, MOD_ALT | MOD_NOREPEAT, VK_SPACE.0 as u32);
            let _ = RegisterHotKey(Some(hwnd), KEYS_MISSION, MOD_CONTROL | MOD_WIN | MOD_NOREPEAT, VK_UP.0 as u32);
        }

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            // Makes letters of key presses, for Launchpad's search line.
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    Ok(())
}

/// Leaves the reason the dock could not start in a text file next to the
/// program, which has no console to print to.
pub fn report_error(error: &windows::core::Error) {
    note(&format!("{error:?}"));
    unsafe { taskbar::show() };
}

pub(crate) fn note(text: &str) {
    let Ok(program) = std::env::current_exe() else { return };
    let file = std::fs::OpenOptions::new().create(true).append(true).open(program.with_file_name(ERROR_FILE));
    if let Ok(mut file) = file {
        let _ = writeln!(file, "{text}");
    }
}

/// Keeps going after something in the scene failed, but leaves a note.
pub(crate) fn tried(done: Result<()>) {
    if let Err(error) = done {
        note(&format!("{error:?}"));
    }
}

/// Lets the compositor show this window the screen behind it.
pub unsafe fn show_what_is_behind(hwnd: HWND) {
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

impl Dock {
    /// Reads what the user keeps in the dock, starting from the taskbar's
    /// pinned apps the first time.
    unsafe fn load_pins(&mut self) {
        let ids = match &self.settings.pins {
            Some(pins) => pins.clone(),
            None => {
                let mut pins = apps::taskbar_pins();
                let explorer = apps::explorer_program();
                let has_explorer = pins.iter().any(|pin| apps::key(pin).is_some_and(|key| key == explorer.to_lowercase()));
                if !has_explorer {
                    pins.insert(0, explorer);
                }
                pins
            }
        };
        self.pins.clear();
        for id in ids {
            let key = apps::key(&id);
            let twice = key.is_some() && self.pins.iter().any(|(_, other)| *other == key);
            if !twice {
                self.pins.push((id, key));
            }
        }
        self.save_pins();
    }

    fn save_pins(&mut self) {
        self.settings.pins = Some(self.pins.iter().map(|(id, _)| id.clone()).collect());
        self.settings.save();
    }

    unsafe fn name(&mut self, id: &str) -> String {
        if let Some(name) = self.names.get(id) {
            return name.clone();
        }
        let name = apps::name(id);
        self.names.insert(id.to_string(), name.clone());
        name
    }

    /// Looks at the main screen. Returns whether its size or scale changed.
    unsafe fn measure(&mut self) -> bool {
        let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return false;
        }
        let (mut dpi, mut dpi_down) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_down);
        let scale = dpi as f32 / 96.0;
        let changed = scale != self.scale || info.rcMonitor != self.screen;
        self.scale = scale;
        self.screen = info.rcMonitor;
        self.free = info.rcWork;
        changed
    }

    fn style(&self) -> Look {
        Look {
            dark: self.dark,
            glass: self.settings.glass,
            scale: self.scale,
            magnify: self.settings.swell(),
            dots: self.settings.dots,
        }
    }

    /// Finds out which apps are open and shows the dock accordingly.
    unsafe fn look(&mut self, animate: bool) {
        let open = apps::open(self.hwnd, &mut self.known);
        let kept = |key: &str| self.pins.iter().any(|(_, pin)| pin.as_deref() == Some(key));
        self.guests.retain(|guest| !kept(guest) && open.iter().any(|app| &app.key == guest));
        for app in &open {
            if !kept(&app.key) && !self.guests.contains(&app.key) {
                self.guests.push(app.key.clone());
            }
        }

        let special = |key: &str, what: What, name: &str| Item {
            key: key.to_string(),
            id: String::new(),
            what,
            name: name.to_string(),
            pinned: true,
            windows: Vec::new(),
        };
        let mut items = vec![
            special(START_KEY, What::Start, "Start"),
            special(LAUNCHPAD_KEY, What::Launchpad, "Launchpad"),
        ];
        for (id, key) in self.pins.clone() {
            let windows = key
                .as_ref()
                .and_then(|key| open.iter().find(|app| &app.key == key))
                .map(|app| app.windows.clone())
                .unwrap_or_default();
            let name = self.name(&id);
            items.push(Item { key: key.unwrap_or_else(|| id.to_lowercase()), id, what: What::App, name, pinned: true, windows });
        }
        for guest in self.guests.clone() {
            let Some(app) = open.iter().find(|app| app.key == guest) else { continue };
            let name = self.name(&app.id);
            items.push(Item {
                key: guest,
                id: app.id.clone(),
                what: What::App,
                name,
                pinned: false,
                windows: app.windows.clone(),
            });
        }
        items.push(special(DIVIDER_KEY, What::Divider, ""));
        items.push(Item { id: apps::BIN.to_string(), ..special(BIN_KEY, What::Bin, "Recycle Bin") });

        let same = items.len() == self.items.len()
            && items.iter().zip(&self.items).all(|(new, old)| new.key == old.key);
        self.items = items;
        let open: Vec<HWND> = self.items.iter().flat_map(|item| item.windows.iter().copied()).collect();
        self.seen.retain(|window| open.contains(window));
        // Front-most first, so that windows found together count as opened
        // in the order they were last used.
        for window in open {
            if !self.seen.contains(&window) {
                self.seen.push(window);
            }
        }
        if same {
            for (index, item) in self.items.iter().enumerate() {
                tried(self.scene.running(index, !item.windows.is_empty()));
            }
        } else {
            self.arrange(animate);
        }

        // The previews follow their app's windows as they open and close.
        if let Some(index) = self.peeking.as_ref().and_then(|key| self.items.iter().position(|item| &item.key == key)) {
            let windows = self.in_order(index);
            if windows.is_empty() {
                self.unpeek();
            } else if self.peek.as_ref().is_some_and(|peek| peek.windows() != windows) {
                self.peek(index);
            }
        } else if self.peeking.is_some() {
            self.unpeek();
        }

        // The menu bar names the app in front.
        let front = GetForegroundWindow();
        let in_front = self.items.iter().find(|item| item.windows.contains(&front));
        // While one of the dock's own menus is open, or Launchpad, the app
        // stays the same.
        let menu = front == self.hwnd
            || self.bar.as_ref().is_some_and(|bar| bar.window() == front)
            || launch::window() == Some(front)
            || mission::window() == Some(front);
        if !menu {
            self.front = in_front.map(|item| item.key.clone());
            self.front_window = if in_front.is_some() { front } else { HWND::default() };
        }
        if let Some(bar) = self.bar.as_mut().filter(|_| !menu) {
            let name = match in_front {
                Some(item) => item.name.as_str(),
                None if apps::ours(front) => "MacOS Interface",
                None => "Desktop",
            };
            tried(bar.app(name));
            // The app's own menus if its window has a menu bar, or else
            // the ones every app has; then the one for its windows.
            let mut titles = Vec::new();
            self.menus.clear();
            if in_front.is_some() {
                titles = apps::menu_titles(front);
                self.menus.extend((0..titles.len()).map(Menu::Own));
                if titles.is_empty() {
                    titles.extend(["File", "Edit", "View"].map(String::from));
                    self.menus.extend([Menu::File, Menu::Edit, Menu::View]);
                }
                titles.push("Window".to_string());
                self.menus.push(Menu::Window);
            }
            tried(bar.menus(&titles));
        }
        if !menu {
            self.language();
        }
        if let Some(bar) = &mut self.bar {
            // Keep hearing about the notification area's icons, and drop
            // those of programs that have gone.
            let behind = tray::stay_first();
            if tray::tidy() {
                tried(bar.icons(&tray::shown()));
            }
            if behind {
                self.catch_up();
            }
        }

        // An app that has opened a window has started.
        let items = &self.items;
        let scene = &self.scene;
        self.starting.retain(|(key, since)| {
            let started = items.iter().find(|item| &item.key == key).is_none_or(|item| !item.windows.is_empty());
            let waiting = !started && since.elapsed() < LONGEST_START;
            if !waiting {
                tried(scene.jump(key, false));
            }
            waiting
        });
        self.point_windows();
    }

    /// Tells the window motions where on the screen each open window's
    /// icon is, which is where the window goes when it is put away.
    fn point_windows(&self) {
        if !self.settings.motion {
            return;
        }
        let top = self.top as f32 + self.plan.icon_top;
        let place = |slot: &layout::Slot| Area {
            left: self.screen.left as f32 + slot.left,
            top,
            right: self.screen.left as f32 + slot.left + slot.width,
            bottom: top + self.plan.icon,
        };
        let icons = self
            .items
            .iter()
            .zip(&self.plan.slots)
            .flat_map(|(item, slot)| item.windows.iter().map(move |window| (window.0 as isize, place(slot))))
            .collect();
        // A window the dock has no icon for goes into the middle of it.
        let middle = self.plan.pill.left + (self.plan.pill.width - self.plan.icon) / 2.0;
        motion::aim(icons, place(&layout::Slot { left: middle, width: self.plan.icon }));
    }

    /// Lays the items out, shows them and puts the window in its place.
    unsafe fn arrange(&mut self, animate: bool) {
        let kinds: Vec<Kind> = self
            .items
            .iter()
            .map(|item| if item.what == What::Divider { Kind::Divider } else { Kind::Icon })
            .collect();
        let style = Style {
            icon: self.settings.icon(),
            magnify: self.settings.swell(),
            scale: self.scale,
        };
        let width = (self.screen.right - self.screen.left) as f32;
        self.plan = layout::plan(width, style, &kinds);

        let pieces: Vec<Piece> = self
            .items
            .iter()
            .map(|item| Piece {
                key: &item.key,
                art: match item.what {
                    What::Start => Art::Start,
                    What::Launchpad => Art::Launchpad,
                    What::Divider => Art::Divider,
                    What::App | What::Bin => Art::Shell(&item.id),
                },
                name: &item.name,
                running: !item.windows.is_empty(),
            })
            .collect();
        tried(self.scene.show(&pieces, &self.plan, animate));
        if animate {
            SetTimer(Some(self.hwnd), TIMER_CLEAR, CLEAR_AFTER, None);
        }
        self.hovered = None;
        self.pressed = None;
        self.stand();
    }

    /// Puts the window along the bottom of the screen and keeps other
    /// windows off the dock's strip, unless the dock hides itself.
    unsafe fn stand(&mut self) {
        let tall = self.plan.height as i32;
        let bottom = if self.settings.hiding {
            if self.kept.take().is_some() {
                // Leaving and joining again is how a bar gives up its strip.
                taskbar::leave(self.hwnd);
                taskbar::join(self.hwnd, WM_BAR);
            }
            if self.settings.replace { self.screen.bottom } else { self.free.bottom }
        } else if self.adjusting {
            // Every other window would be resized with each step of the
            // slider; the strip is settled when the slider is let go.
            self.kept.map_or(self.screen.bottom, |strip| strip.bottom)
        } else {
            let wanted = RECT { top: self.screen.bottom - self.plan.strip(), ..self.screen };
            let strip = taskbar::offer(self.hwnd, wanted, false);
            if self.kept != Some(strip) {
                self.kept = Some(strip);
                taskbar::keep(self.hwnd, strip, false);
            }
            strip.bottom
        };
        self.top = bottom - tall;
        let _ = SetWindowPos(
            self.hwnd,
            Some(HWND_TOPMOST),
            self.screen.left,
            bottom - tall,
            self.screen.right - self.screen.left,
            tall,
            SWP_NOACTIVATE,
        );
        if let (Some(_), Some(peek)) = (&self.peeking, &self.peek) {
            peek.raise();
        }
        self.shape();
        self.point_windows();
    }

    /// Limits the window to the part that should take clicks right now, so
    /// that the rest of its area belongs to the windows behind it.
    unsafe fn shape(&self) {
        let busy = self.inside || !self.starting.is_empty();
        let part = if self.tucked {
            // A line along the screen edge that brings the dock back.
            let line = (2.0 * self.scale).ceil() as i32;
            Some((0, self.plan.height as i32 - line, self.plan.width as i32, self.plan.height as i32))
        } else if busy {
            None
        } else {
            Some(self.plan.rest())
        };
        let region = part.map(|(left, top, right, bottom)| CreateRectRgn(left, top, right, bottom));
        SetWindowRgn(self.hwnd, region, true);
    }

    unsafe fn pointer(&mut self, x: f32, y: f32, held: bool) {
        if self.tucked {
            self.tucked = false;
            tried(self.scene.tuck(false));
            self.shape();
            SetTimer(Some(self.hwnd), TIMER_TUCK, TUCK_AFTER * 2, None);
        }
        if !self.plan.holds(x, y) {
            if self.inside {
                self.leave();
            }
            return;
        }
        if !self.inside {
            self.inside = true;
            let _ = KillTimer(Some(self.hwnd), TIMER_SETTLE);
            let _ = KillTimer(Some(self.hwnd), TIMER_TUCK);
            self.shape();
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut track);
            tried(self.scene.pointer(x));
            tried(self.scene.swell(true));
        }
        tried(self.scene.pointer(x));
        let hovered = self.plan.hit(x);
        if hovered != self.hovered {
            self.hovered = hovered;
            tried(self.scene.name(hovered));
            self.aim();
        }

        if !held {
            self.drag = None;
        }
        let Some(drag) = &mut self.drag else { return };
        if !drag.moved && (x - drag.from).abs() > DRAG_FROM * self.scale {
            drag.moved = true;
        }
        if !drag.moved {
            return;
        }
        // The icon takes the place of whichever app the pointer is on, and
        // the others make room.
        let key = drag.key.clone();
        tried(self.scene.name(None));
        self.unpeek();
        let over = hovered.and_then(|index| self.items.get(index).map(|item| (index, item)));
        if let Some((index, item)) = over {
            if item.what == What::App && item.key != key {
                self.move_app(&key, index);
            }
        }
    }

    /// Moves an app to where the item at `index` is. Wherever it lands, it
    /// is kept in the dock from then on.
    unsafe fn move_app(&mut self, key: &str, index: usize) {
        let apps: Vec<usize> =
            (0..self.items.len()).filter(|&at| self.items[at].what == What::App).collect();
        let (Some(to), Some(moved)) = (
            apps.iter().position(|&at| at == index),
            self.items.iter().find(|item| item.key == key),
        ) else {
            return;
        };
        let pin = match self.pins.iter().position(|(id, _)| id == &moved.id) {
            Some(at) => self.pins.remove(at),
            None => (moved.id.clone(), Some(moved.key.clone())),
        };
        // Apps that are only open stand after the kept ones.
        self.pins.insert(to.min(self.pins.len()), pin);
        self.save_pins();
        self.look(true);
    }

    /// Whether the item at `index` is an app with windows to choose from.
    fn has_previews(&self, index: usize) -> bool {
        self.settings.previews
            && self.items.get(index).is_some_and(|item| item.what == What::App && item.windows.len() >= PEEK_FROM)
    }

    /// The windows of the item at `index` in the order they were opened.
    fn in_order(&self, index: usize) -> Vec<HWND> {
        let mut windows = self.items.get(index).map(|item| item.windows.clone()).unwrap_or_default();
        windows.sort_by_key(|window| self.seen.iter().position(|seen| seen == window));
        windows
    }

    /// Takes up what the pointer is on now, as far as the previews go: they
    /// come up a moment after it stops on an app with several windows,
    /// follow it at once to the next such app, and go when it moves on to
    /// anything else.
    unsafe fn aim(&mut self) {
        let _ = KillTimer(Some(self.hwnd), TIMER_PEEK);
        let hovered = self.hovered.filter(|&index| self.has_previews(index));
        let shown = self.peeking.is_some();
        match hovered {
            Some(index) if self.peeking.as_ref() == Some(&self.items[index].key) => {
                let _ = KillTimer(Some(self.hwnd), TIMER_UNPEEK);
                tried(self.scene.name(None));
            }
            Some(index) if shown => self.peek(index),
            Some(_) => {
                SetTimer(Some(self.hwnd), TIMER_PEEK, PEEK_AFTER, None);
            }
            None if shown && self.hovered.is_some() => self.unpeek(),
            // Off the dock: the pointer may be on its way to the previews.
            None if shown => {
                SetTimer(Some(self.hwnd), TIMER_UNPEEK, UNPEEK_AFTER, None);
            }
            None => {}
        }
    }

    /// Shows the previews of the windows of the item at `index`, above it
    /// where its name would be.
    unsafe fn peek(&mut self, index: usize) {
        let _ = KillTimer(Some(self.hwnd), TIMER_UNPEEK);
        let (Some(slot), Some(item)) = (self.plan.slots.get(index), self.items.get(index)) else { return };
        let middle = self.screen.left + (slot.left + slot.width / 2.0) as i32;
        let bottom = self.top + self.plan.label_bottom as i32;
        let key = item.key.clone();
        let windows = self.in_order(index);
        if self.peek.is_none() {
            match Peek::new(&self.compositor, self.painter.clone(), peek_event) {
                Ok(peek) => self.peek = Some(peek),
                Err(error) => return note(&format!("{error:?}")),
            }
        }
        let Some(peek) = &mut self.peek else { return };
        match peek.show(&windows, middle, bottom, self.screen, self.scale, self.dark, self.settings.glass) {
            Ok(()) => {
                self.peeking = Some(key);
                tried(self.scene.name(None));
            }
            Err(error) => {
                note(&format!("{error:?}"));
                self.unpeek();
            }
        }
    }

    /// Puts the previews away.
    unsafe fn unpeek(&mut self) {
        let _ = KillTimer(Some(self.hwnd), TIMER_PEEK);
        let _ = KillTimer(Some(self.hwnd), TIMER_UNPEEK);
        if self.peeking.take().is_some() {
            if let Some(peek) = &mut self.peek {
                peek.hide();
            }
            if self.settings.hiding && !self.inside {
                SetTimer(Some(self.hwnd), TIMER_TUCK, TUCK_AFTER, None);
            }
        }
    }

    /// Something happened on the row of previews.
    unsafe fn peek_event(&mut self, event: peek::Event) -> Option<Then> {
        let peek = self.peek.as_mut()?;
        match event {
            peek::Event::Pointer(x, y) => {
                let _ = KillTimer(Some(self.hwnd), TIMER_UNPEEK);
                tried(peek.pointer(Some((x, y))));
            }
            peek::Event::Left => {
                tried(peek.pointer(None));
                SetTimer(Some(self.hwnd), TIMER_UNPEEK, UNPEEK_AFTER, None);
            }
            peek::Event::Click(x, y) => match peek.hit(x, y)? {
                Hit::Show(window) => {
                    self.unpeek();
                    return Some(Then::Forward(window));
                }
                // The row stays, and closes up once the window has gone.
                Hit::Close(window) => return Some(Then::Close(vec![window])),
            },
        }
        None
    }

    unsafe fn leave(&mut self) {
        self.inside = false;
        self.hovered = None;
        self.aim();
        if let Some(pressed) = self.pressed.take() {
            tried(self.scene.press(pressed, false));
        }
        tried(self.scene.name(None));
        tried(self.scene.swell(false));
        SetTimer(Some(self.hwnd), TIMER_SETTLE, SETTLE_AFTER, None);
        SetTimer(Some(self.hwnd), TIMER_REST, REST_AFTER, None);
        if self.settings.hiding {
            SetTimer(Some(self.hwnd), TIMER_TUCK, TUCK_AFTER, None);
        }
    }

    unsafe fn click(&mut self, index: usize) -> Option<Then> {
        let item = self.items.get(index)?;
        match item.what {
            What::Start => Some(Then::StartMenu),
            What::Launchpad => Some(Then::Launchpad),
            What::Divider => None,
            What::Bin => Some(Then::Open(item.id.clone())),
            What::App if item.windows.is_empty() => self.open(index),
            What::App => {
                let front = GetForegroundWindow();
                Some(match item.windows.iter().position(|&window| window == front) {
                    // Already in front: go on to its next window, or put its
                    // only window away.
                    Some(_) if item.windows.len() > 1 => Then::Forward(*item.windows.last()?),
                    Some(_) => Then::Minimize(vec![front]),
                    None => Then::Forward(item.windows[0]),
                })
            }
        }
    }

    /// Starts an app; its icon jumps until it has a window.
    unsafe fn open(&mut self, index: usize) -> Option<Then> {
        let item = self.items.get(index)?;
        if item.windows.is_empty() && !self.starting.iter().any(|(key, _)| key == &item.key) {
            self.starting.push((item.key.clone(), Instant::now()));
            if self.settings.bounce {
                tried(self.scene.jump(&item.key, true));
            }
            self.shape();
            SetTimer(Some(self.hwnd), TIMER_LOOK, 1000, None);
        }
        Some(Then::Open(item.id.clone()))
    }

    unsafe fn menu(&mut self, index: Option<usize>) -> HMENU {
        let add = |menu: HMENU, flags, command: usize, text: &str| {
            let _ = AppendMenuW(menu, flags, command, &HSTRING::from(text));
        };
        let line = |menu: HMENU| {
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        };
        let tick = |on: bool| if on { MF_CHECKED } else { MF_STRING };

        self.unpeek();
        let menu = CreatePopupMenu().unwrap_or_default();
        let item = index.and_then(|index| self.items.get(index));
        self.menu_for = item.map(|item| item.key.clone());
        self.menu_open = true;
        match item.map(|item| item.what) {
            Some(What::App) => {
                let item = item.unwrap();
                add(menu, MF_GRAYED, 0, &item.name);
                line(menu);
                // Its windows, to pick one; the one in front is ticked.
                let front = GetForegroundWindow();
                self.menu_windows = item.windows.clone();
                for (index, &window) in item.windows.iter().enumerate() {
                    let mut title = apps::title(window);
                    if title.chars().count() > LONGEST_TITLE {
                        title = title.chars().take(LONGEST_TITLE).collect::<String>() + "…";
                    }
                    add(menu, tick(window == front), CMD_WINDOW + index, &title);
                }
                if !item.windows.is_empty() {
                    line(menu);
                }
                add(menu, MF_STRING, CMD_OPEN, if item.windows.is_empty() { "Open" } else { "New Window" });
                add(menu, tick(item.pinned), CMD_KEEP, "Keep in Dock");
                match item.windows.len() {
                    0 => {}
                    1 => add(menu, MF_STRING, CMD_CLOSE, "Close Window"),
                    _ => add(menu, MF_STRING, CMD_CLOSE, "Close All Windows"),
                }
                line(menu);
            }
            Some(What::Bin) => {
                add(menu, MF_STRING, CMD_OPEN, "Open");
                add(menu, MF_STRING, CMD_EMPTY, "Empty Recycle Bin");
                line(menu);
            }
            Some(What::Start) => {
                add(menu, MF_STRING, CMD_OPEN, "Open Start");
                line(menu);
            }
            Some(What::Launchpad) => {
                add(menu, MF_STRING, CMD_OPEN, "Open Launchpad");
                line(menu);
            }
            _ => {}
        }

        // The rest is the Mac's own dock menu.
        add(menu, MF_STRING, CMD_HIDING, if self.settings.hiding { "Turn Hiding Off" } else { "Turn Hiding On" });
        let magnified = self.settings.magnify > 0.0;
        add(menu, MF_STRING, CMD_MAGNIFY, if magnified { "Turn Magnification Off" } else { "Turn Magnification On" });
        add(menu, MF_STRING, CMD_SETTINGS, "Dock Settings…");
        line(menu);
        add(menu, MF_STRING, CMD_MISSION, "Mission Control");
        add(menu, MF_STRING, CMD_TASKS, "Task Manager");
        add(menu, MF_STRING, CMD_QUIT, "Quit MacOS Interface");
        menu
    }

    /// Does what was chosen from the menu.
    unsafe fn command(&mut self, command: usize) -> Option<Then> {
        self.menu_open = false;
        let index = self.menu_for.take().and_then(|key| self.items.iter().position(|item| item.key == key));
        match command {
            CMD_OPEN => match self.items.get(index?)?.what {
                What::Start => return Some(Then::StartMenu),
                What::Launchpad => return Some(Then::Launchpad),
                What::Bin => return Some(Then::Open(apps::BIN.to_string())),
                _ => return self.open(index?),
            },
            CMD_KEEP => {
                let item = self.items.get(index?)?;
                match item.pinned {
                    true => self.pins.retain(|(id, _)| id != &item.id),
                    false => self.pins.push((item.id.clone(), Some(item.key.clone()))),
                }
                self.save_pins();
                self.look(true);
            }
            CMD_CLOSE => return Some(Then::Close(self.items.get(index?)?.windows.clone())),
            CMD_EMPTY => return Some(Then::EmptyBin),
            CMD_HIDING => self.adjust(Change::Switch(prefs::HIDING, !self.settings.hiding)),
            CMD_MAGNIFY => {
                let magnify = if self.settings.magnify > 0.0 { 0.0 } else { USUAL_MAGNIFY };
                self.adjust(Change::Slider(prefs::MAGNIFY, magnify));
                self.settings.save();
            }
            CMD_SETTINGS => return Some(Then::Settings(self.values(), self.dark, self.scale)),
            CMD_QUIT => return Some(Then::Quit),
            CMD_TASKS => return Some(Then::Open("taskmgr.exe".to_string())),
            CMD_MISSION => return Some(Then::MissionControl),
            CMD_CLOSE_WINDOW => return Some(Then::Close(vec![self.front_window])),
            CMD_MINIMIZE => return Some(Then::Minimize(vec![self.front_window])),
            CMD_ZOOM => return Some(Then::Zoom(self.front_window)),
            CMD_NEW | CMD_UNDO | CMD_REDO | CMD_CUT | CMD_COPY | CMD_PASTE | CMD_ALL | CMD_FULL_SCREEN => {
                let keys = match command {
                    CMD_FULL_SCREEN => vec![KEY_F11],
                    CMD_NEW => vec![KEY_CONTROL, b'N' as u16],
                    CMD_UNDO => vec![KEY_CONTROL, b'Z' as u16],
                    CMD_REDO => vec![KEY_CONTROL, b'Y' as u16],
                    CMD_CUT => vec![KEY_CONTROL, b'X' as u16],
                    CMD_COPY => vec![KEY_CONTROL, b'C' as u16],
                    CMD_PASTE => vec![KEY_CONTROL, b'V' as u16],
                    _ => vec![KEY_CONTROL, b'A' as u16],
                };
                return Some(Then::Keys(self.front_window, keys));
            }
            CMD_ABOUT => return Some(Then::Open("ms-settings:about".to_string())),
            CMD_SYSTEM => return Some(Then::Open("ms-settings:".to_string())),
            CMD_LOCK => return Some(Then::Lock),
            CMD_SIGN_OUT => return Some(Then::Ask("Are you sure you want to sign out now?", "/l")),
            CMD_RESTART => {
                return Some(Then::Ask("Are you sure you want to restart your computer now?", "/r /t 0"));
            }
            CMD_SHUT_DOWN => {
                return Some(Then::Ask("Are you sure you want to shut down your computer now?", "/s /t 0"));
            }
            CMD_HIDE => return Some(Then::Minimize(self.items.get(index?)?.windows.clone())),
            CMD_KEYBOARD => return Some(Then::Open("ms-settings:regionlanguage".to_string())),
            _ if (CMD_LANGUAGE..CMD_WINDOW).contains(&command) => {
                let layout = *self.menu_layouts.get(command - CMD_LANGUAGE)?;
                return Some(Then::Language(self.typing, layout));
            }
            _ if command >= CMD_WINDOW => {
                return self.menu_windows.get(command - CMD_WINDOW).map(|&window| Then::Forward(window));
            }
            _ => {}
        }
        None
    }

    /// Puts up the menu bar, and starts noting the notification area's
    /// icons for it, as far as the settings ask for them.
    unsafe fn raise_bar(&mut self) {
        if !self.settings.bar {
            return;
        }
        if self.bar.is_none() {
            match Bar::new(&self.compositor, self.painter.clone(), bar_event) {
                Ok(bar) => self.bar = Some(bar),
                Err(error) => return note(&format!("{error:?}")),
            }
        }
        self.fit_bar();
        language::watch_keys(self.hwnd, true);
        if self.settings.tray {
            self.own_call = Instant::now() + OWN_CALL;
            tried(tray::start(self.hwnd, WM_ICONS));
        } else {
            tray::stop();
        }
        self.place_tray();
    }

    unsafe fn drop_bar(&mut self) {
        language::watch_keys(self.hwnd, false);
        tray::stop();
        if let Some(bar) = self.bar.take() {
            bar.close();
        }
    }

    /// Lays the menu bar out for the screen and look of the moment.
    unsafe fn fit_bar(&mut self) {
        if let Some(bar) = &mut self.bar {
            tried(bar.fit(self.screen, self.scale, self.dark, self.settings.glass));
            tried(bar.icons(&tray::shown()));
        }
        self.place_tray();
    }

    unsafe fn place_tray(&self) {
        if let Some(place) = self.bar.as_ref().and_then(|bar| bar.place()) {
            tray::place(place);
        }
    }

    /// The menu under the Windows mark, after the Mac's Apple menu.
    unsafe fn system_menu(&mut self) -> HMENU {
        let menu = CreatePopupMenu().unwrap_or_default();
        let add = |command: usize, text: &str| {
            let _ = AppendMenuW(menu, MF_STRING, command, &HSTRING::from(text));
        };
        let line = || {
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        };
        self.menu_for = None;
        self.menu_open = true;
        add(CMD_ABOUT, "About This PC");
        line();
        add(CMD_SYSTEM, "System Settings…");
        add(CMD_SETTINGS, "Dock Settings…");
        add(CMD_MISSION, "Mission Control");
        add(CMD_TASKS, "Task Manager");
        line();
        add(CMD_LOCK, "Lock Screen");
        add(CMD_SIGN_OUT, "Sign Out…");
        add(CMD_RESTART, "Restart…");
        add(CMD_SHUT_DOWN, "Shut Down…");
        menu
    }

    /// The menu under the name of the app in front.
    unsafe fn front_menu(&mut self) -> Option<HMENU> {
        let item = self.items.iter().find(|item| Some(&item.key) == self.front.as_ref())?;
        let menu = CreatePopupMenu().ok()?;
        let _ = AppendMenuW(menu, MF_STRING, CMD_HIDE, &HSTRING::from(format!("Hide {}", item.name)));
        let _ = AppendMenuW(menu, MF_STRING, CMD_CLOSE, &HSTRING::from(format!("Quit {}", item.name)));
        self.menu_for = Some(item.key.clone());
        self.menu_open = true;
        Some(menu)
    }

    /// One of the menus after the app's name in the menu bar.
    unsafe fn bar_menu(&mut self, index: usize) -> Option<Then> {
        let window = self.front_window;
        let at = self.bar.as_ref().and_then(|bar| bar.menu_at(index));
        let menu = *self.menus.get(index)?;
        if let Menu::Own(part) = menu {
            self.menu_open = true;
            return Some(Then::OwnMenu(apps::menu_copy(window, part)?, window, at));
        }
        let item = self.items.iter().find(|item| Some(&item.key) == self.front.as_ref())?;
        let popup = CreatePopupMenu().ok()?;
        let add = |flags, command: usize, text: &str| {
            let _ = AppendMenuW(popup, flags, command, &HSTRING::from(text));
        };
        let line = || {
            let _ = AppendMenuW(popup, MF_SEPARATOR, 0, PCWSTR::null());
        };
        match menu {
            Menu::File => {
                add(MF_STRING, CMD_NEW, "New Window\tCtrl+N");
                line();
                add(MF_STRING, CMD_CLOSE_WINDOW, "Close Window\tAlt+F4");
            }
            Menu::Edit => {
                add(MF_STRING, CMD_UNDO, "Undo\tCtrl+Z");
                add(MF_STRING, CMD_REDO, "Redo\tCtrl+Y");
                line();
                add(MF_STRING, CMD_CUT, "Cut\tCtrl+X");
                add(MF_STRING, CMD_COPY, "Copy\tCtrl+C");
                add(MF_STRING, CMD_PASTE, "Paste\tCtrl+V");
                add(MF_STRING, CMD_ALL, "Select All\tCtrl+A");
            }
            Menu::View => add(MF_STRING, CMD_FULL_SCREEN, "Enter Full Screen\tF11"),
            _ => {
                add(MF_STRING, CMD_MINIMIZE, "Minimize");
                add(MF_STRING, CMD_ZOOM, "Zoom");
                line();
                // The app's windows, to pick one; the one in front is ticked.
                self.menu_windows = item.windows.clone();
                for (index, &other) in item.windows.iter().enumerate() {
                    let mut title = apps::title(other);
                    if title.chars().count() > LONGEST_TITLE {
                        title = title.chars().take(LONGEST_TITLE).collect::<String>() + "…";
                    }
                    add(if other == window { MF_CHECKED } else { MF_STRING }, CMD_WINDOW + index, &title);
                }
                line();
                add(MF_STRING, CMD_MISSION, "Mission Control");
            }
        }
        self.menu_for = Some(item.key.clone());
        self.menu_open = true;
        Some(Then::Menu(popup, true))
    }

    /// Shows in the menu bar which language the app in front types in.
    unsafe fn language(&mut self) {
        let window = language::typing();
        if apps::ours(window) {
            return;
        }
        if let Some(bar) = &mut self.bar {
            tried(bar.language(&language::of(window).1));
        }
    }

    /// The keyboard's languages, to pick one; the one in use is ticked.
    unsafe fn language_menu(&mut self) -> HMENU {
        let menu = CreatePopupMenu().unwrap_or_default();
        self.typing = language::typing();
        let (current, _) = language::of(self.typing);
        let layouts = language::all();
        for (index, (layout, name)) in layouts.iter().enumerate() {
            let tick = if *layout == current { MF_CHECKED } else { MF_STRING };
            let _ = AppendMenuW(menu, tick, CMD_LANGUAGE + index, &HSTRING::from(name.as_str()));
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, CMD_KEYBOARD, &HSTRING::from("Keyboard Settings…"));
        self.menu_layouts = layouts.into_iter().map(|(layout, _)| layout).collect();
        self.menu_for = None;
        self.menu_open = true;
        menu
    }

    /// Asks programs for their notification-area icons again, some of
    /// which may have gone unnoticed.
    unsafe fn catch_up(&mut self) {
        let before = self.own_call;
        // The dock hears the question too, and must not take it for the
        // taskbar having started anew.
        self.own_call = Instant::now() + OWN_CALL;
        if !tray::catch_up() {
            self.own_call = before;
        }
    }

    /// Something happened on the menu bar.
    unsafe fn bar_event(&mut self, event: bar::Event) -> Option<Then> {
        match event {
            bar::Event::Minute => {
                if let Some(bar) = &mut self.bar {
                    tried(bar.tick());
                }
                if tray::stay_first() {
                    self.catch_up();
                }
            }
            bar::Event::Moved => self.fit_bar(),
            bar::Event::Pointer => self.language(),
            bar::Event::Click(x, right) => {
                return match self.bar.as_ref()?.spot(x)? {
                    Spot::Mark => Some(Then::Menu(self.system_menu(), true)),
                    Spot::App => Some(Then::Menu(self.front_menu()?, true)),
                    Spot::Menu(index) => self.bar_menu(index),
                    Spot::Icon(key) => {
                        // Two clicks in quick succession are a double click.
                        let quick = Duration::from_millis(GetDoubleClickTime() as u64);
                        let second = !right
                            && self.clicked.take().is_some_and(|(icon, when)| icon == key && when.elapsed() <= quick);
                        if !right && !second {
                            self.clicked = Some((key, Instant::now()));
                        }
                        Some(Then::Icon(key, right, second))
                    }
                    // Windows' quick settings and its notifications with
                    // the calendar.
                    Spot::Switches => Some(Then::WindowsKey(b'A')),
                    Spot::Bell | Spot::Clock => Some(Then::WindowsKey(b'N')),
                    Spot::Language => Some(Then::Menu(self.language_menu(), true)),
                };
            }
        }
        None
    }

    /// The settings as the settings window shows them.
    fn values(&self) -> Values {
        let mut switches = [false; 10];
        switches[prefs::MOTION] = self.settings.motion;
        switches[prefs::GENIE] = self.settings.genie;
        switches[prefs::PREVIEWS] = self.settings.previews;
        switches[prefs::HIDING] = self.settings.hiding;
        switches[prefs::BOUNCE] = self.settings.bounce;
        switches[prefs::DOTS] = self.settings.dots;
        switches[prefs::BAR] = self.settings.bar;
        switches[prefs::TRAY] = self.settings.tray;
        switches[prefs::REPLACE] = self.settings.replace;
        switches[prefs::AUTOSTART] = settings::autostart();
        Values { sliders: [self.settings.size, self.settings.magnify, self.settings.glass], switches }
    }

    /// Takes up a change to the settings, from the settings window or the
    /// menu.
    unsafe fn adjust(&mut self, change: Change) {
        match change {
            Change::Slider(prefs::SIZE, value) => {
                self.settings.size = value;
                self.restyle();
            }
            Change::Slider(prefs::MAGNIFY, value) => {
                self.settings.magnify = value;
                self.restyle();
            }
            Change::Slider(_, value) => {
                self.settings.glass = value;
                tried(self.scene.tint(value));
                if let Some(bar) = &self.bar {
                    tried(bar.tint(value));
                }
            }
            Change::Holding(held) => {
                self.adjusting = held;
                if !held {
                    self.settings.save();
                    self.stand();
                }
            }
            Change::Closed => {
                self.adjusting = false;
                self.scene.keep_icons(false);
                self.settings.save();
            }
            Change::Switch(which, on) => {
                match which {
                    prefs::HIDING => {
                        self.settings.hiding = on;
                        let _ = KillTimer(Some(self.hwnd), TIMER_TUCK);
                        if on {
                            SetTimer(Some(self.hwnd), TIMER_TUCK, TUCK_AFTER, None);
                        } else if self.tucked {
                            self.tucked = false;
                            tried(self.scene.tuck(false));
                        }
                        self.stand();
                    }
                    prefs::BOUNCE => self.settings.bounce = on,
                    prefs::PREVIEWS => {
                        self.settings.previews = on;
                        self.unpeek();
                    }
                    prefs::DOTS => {
                        self.settings.dots = on;
                        self.restyle();
                    }
                    prefs::BAR => {
                        self.settings.bar = on;
                        match on {
                            true => {
                                self.raise_bar();
                                self.look(false);
                            }
                            false => self.drop_bar(),
                        }
                    }
                    prefs::TRAY => {
                        self.settings.tray = on;
                        self.raise_bar();
                        self.fit_bar();
                    }
                    prefs::REPLACE => {
                        self.settings.replace = on;
                        match on {
                            true => taskbar::hide(),
                            false => taskbar::show(),
                        }
                        self.measure();
                        self.stand();
                    }
                    prefs::AUTOSTART => settings::set_autostart(on),
                    prefs::MOTION => {
                        self.settings.motion = on;
                        match on {
                            true => {
                                motion::start(self.hwnd, self.settings.genie);
                                self.point_windows();
                            }
                            false => motion::stop(),
                        }
                    }
                    prefs::GENIE => {
                        self.settings.genie = on;
                        motion::choose(on);
                    }
                    _ => {}
                }
                self.settings.save();
            }
        }
    }

    /// Builds the scene anew after a change to how it looks.
    unsafe fn restyle(&mut self) {
        self.unpeek();
        tried(self.scene.restyle(self.style()));
        self.arrange(false);
    }

    /// Paints everything again with a new painter, the graphics card having
    /// lost what the old one painted.
    unsafe fn repaint(&mut self) {
        let painter = match Painter::new(&self.compositor, self.painter.software) {
            Ok(painter) => Rc::new(painter),
            Err(error) => return note(&format!("{error:?}")),
        };
        tried(painter.tell_when_lost(self.hwnd, WM_REPAINT));
        self.painter = painter.clone();
        launch::discard();
        mission::discard();
        self.unpeek();
        if let Some(peek) = &mut self.peek {
            peek.repaint(painter.clone());
        }
        self.scene.repaint(painter.clone());
        self.arrange(false);
        if let Some(bar) = &mut self.bar {
            tried(bar.repaint(painter));
            tried(bar.icons(&tray::shown()));
        }
    }

    unsafe fn handle(&mut self, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<Then> {
        let x = (lparam.0 & 0xffff) as i16 as f32;
        let y = ((lparam.0 >> 16) & 0xffff) as i16 as f32;
        match message {
            WM_MOUSEMOVE => self.pointer(x, y, wparam.0 & LEFT_BUTTON != 0),
            WM_MOUSELEAVE => {
                if self.inside {
                    self.leave();
                }
            }
            WM_LBUTTONDOWN => {
                self.pointer(x, y, true);
                self.pressed = self.hovered;
                if let Some(pressed) = self.pressed {
                    tried(self.scene.press(pressed, true));
                    let item = &self.items[pressed];
                    if item.what == What::App {
                        self.drag = Some(Drag { key: item.key.clone(), from: x, moved: false });
                        // Keeps the mouse with the dock while the button
                        // is down, even off its edge.
                        SetCapture(self.hwnd);
                    }
                }
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                if self.drag.take().is_some_and(|drag| drag.moved) {
                    if let Some(pressed) = self.pressed.take() {
                        tried(self.scene.press(pressed, false));
                    }
                    return None;
                }
                if let Some(pressed) = self.pressed.take() {
                    tried(self.scene.press(pressed, false));
                    if self.hovered == Some(pressed) {
                        return self.click(pressed);
                    }
                }
            }
            WM_RBUTTONUP => {
                self.pointer(x, y, false);
                return Some(Then::Menu(self.menu(self.hovered), false));
            }
            WM_TRAY => {
                let event = lparam.0 as u32;
                if event == WM_RBUTTONUP || event == WM_LBUTTONUP {
                    return Some(Then::Menu(self.menu(None), false));
                }
            }
            WM_BAR => match wparam.0 as u32 {
                // A game or film has taken the whole screen: step aside.
                ABN_FULLSCREENAPP => {
                    self.unpeek();
                    return Some(Then::Visible(lparam.0 == 0));
                }
                ABN_POSCHANGED => self.stand(),
                _ => {}
            },
            WM_TIMER => {
                let _ = KillTimer(Some(self.hwnd), wparam.0);
                match wparam.0 {
                    TIMER_LOOK => {
                        self.look(true);
                        SetTimer(Some(self.hwnd), TIMER_REST, REST_AFTER, None);
                        if !self.starting.is_empty() {
                            SetTimer(Some(self.hwnd), TIMER_LOOK, 1000, None);
                        } else if !self.inside {
                            self.shape();
                        }
                    }
                    TIMER_SETTLE => self.shape(),
                    TIMER_PEEK => {
                        let ready = self.inside && !self.menu_open && !self.drag.as_ref().is_some_and(|drag| drag.moved);
                        if let Some(index) = self.hovered.filter(|&index| ready && self.has_previews(index)) {
                            self.peek(index);
                        }
                    }
                    TIMER_UNPEEK => self.unpeek(),
                    TIMER_LANGUAGE => {
                        self.language();
                        SetTimer(Some(self.hwnd), TIMER_LANGUAGE_AGAIN, LANGUAGE_AGAIN, None);
                    }
                    TIMER_LANGUAGE_AGAIN => self.language(),
                    TIMER_TUCK => {
                        let busy = self.inside || self.menu_open || self.peeking.is_some();
                        if self.settings.hiding && !busy && !self.tucked {
                            self.tucked = true;
                            tried(self.scene.tuck(true));
                            SetTimer(Some(self.hwnd), TIMER_SETTLE, SETTLE_AFTER, None);
                        }
                    }
                    TIMER_CLEAR => tried(self.scene.clear_away()),
                    // Most of what the dock loaded to build itself is not
                    // needed again until something changes; Windows may
                    // have that memory back meanwhile.
                    TIMER_REST => {
                        if !self.inside && self.starting.is_empty() {
                            let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
                        }
                    }
                    _ => {}
                }
            }
            WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => {
                let dark = !settings::light_theme();
                let recoloured = dark != self.dark;
                self.dark = dark;
                let free = self.free;
                let resized = self.measure();
                if recoloured || resized {
                    self.restyle();
                    self.fit_bar();
                } else if free != self.free {
                    self.stand();
                }
            }
            WM_REPAINT => self.repaint(),
            WM_HOTKEY if wparam.0 as i32 == KEYS_LAUNCHPAD => return Some(Then::Launchpad),
            WM_SHOW if wparam.0 == SHOW_LAUNCHPAD => return Some(Then::Launchpad),
            WM_HOTKEY if wparam.0 as i32 == KEYS_MISSION => return Some(Then::MissionControl),
            WM_SHOW if wparam.0 == SHOW_MISSION => return Some(Then::MissionControl),
            WM_ICONS => {
                if let Some(bar) = &mut self.bar {
                    tried(bar.icons(&tray::shown()));
                }
            }
            WM_ENDSESSION => {
                if wparam.0 != 0 && self.settings.replace {
                    taskbar::show();
                }
            }
            _ if message == self.shell_changed => {
                SetTimer(Some(self.hwnd), TIMER_LOOK, LOOK_AFTER, None);
            }
            _ if message == self.shell_restarted => {
                if Instant::now() < self.own_call {
                    return None;
                }
                // Explorer started again: it has a new taskbar and has
                // forgotten both the tray icon and the dock's strip.
                add_tray_icon(self.hwnd);
                taskbar::join(self.hwnd, WM_BAR);
                self.kept = None;
                if self.settings.replace {
                    taskbar::hide();
                }
                self.stand();
                if let Some(bar) = self.bar.take() {
                    bar.close();
                }
                self.raise_bar();
            }
            _ => {}
        }
        None
    }

    unsafe fn shut_down(&mut self) {
        let _ = UnregisterHotKey(Some(self.hwnd), KEYS_LAUNCHPAD);
        let _ = UnregisterHotKey(Some(self.hwnd), KEYS_MISSION);
        motion::stop();
        prefs::close();
        launch::discard();
        mission::discard();
        self.unpeek();
        if let Some(peek) = self.peek.take() {
            peek.close();
        }
        self.drop_bar();
        let _ = Shell_NotifyIconW(NIM_DELETE, &tray_icon(self.hwnd));
        taskbar::leave(self.hwnd);
        if self.settings.replace {
            taskbar::show();
        }
    }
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
    for (slot, unit) in data.szTip.iter_mut().zip("MacOS Interface".encode_utf16()) {
        *slot = unit;
    }
    let _ = Shell_NotifyIconW(NIM_ADD, &data);
}

/// Runs `work` on the dock unless it is already in use further up the call
/// stack, which happens when Windows calls this window from inside a call
/// the dock made.
fn with_dock<T>(work: impl FnOnce(&mut Dock) -> T) -> Option<T> {
    DOCK.with(|dock| dock.try_borrow_mut().ok().and_then(|mut dock| dock.as_mut().map(work)))
}

/// The previews' way of telling the dock what happened on them.
fn peek_event(event: peek::Event) {
    let Some((hwnd, mut then)) = with_dock(|dock| (dock.hwnd, unsafe { dock.peek_event(event) })) else {
        return;
    };
    while let Some(step) = then {
        then = unsafe { carry_out(hwnd, step) };
    }
}

/// The menu bar's way of telling the dock what happened on it.
fn bar_event(event: bar::Event) {
    let Some((hwnd, mut then)) = with_dock(|dock| (dock.hwnd, unsafe { dock.bar_event(event) })) else {
        return;
    };
    while let Some(step) = then {
        then = unsafe { carry_out(hwnd, step) };
    }
}

/// The settings window's way of telling the dock what the user changed.
fn settings_changed(change: Change) {
    with_dock(|dock| unsafe { dock.adjust(change) });
}

unsafe fn carry_out(hwnd: HWND, then: Then) -> Option<Then> {
    match then {
        Then::Menu(menu, below) => {
            let mut cursor = POINT::default();
            let _ = GetCursorPos(&mut cursor);
            if below {
                // The menu bar's menus hang from its lower edge.
                let bar = with_dock(|dock| dock.bar.as_ref().and_then(|bar| bar.place())).flatten();
                if let Some(bar) = bar {
                    cursor.y = bar.bottom;
                }
            }
            // Without this the menu does not close when the user clicks
            // elsewhere.
            let before = GetForegroundWindow();
            let _ = SetForegroundWindow(hwnd);
            let command = TrackPopupMenu(
                menu,
                TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY | if below { TPM_TOPALIGN } else { TPM_BOTTOMALIGN },
                cursor.x,
                cursor.y,
                None,
                hwnd,
                None,
            );
            let _ = DestroyMenu(menu);
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            // The app that was in use gets the keyboard back.
            if before != hwnd && GetForegroundWindow() == hwnd && IsWindow(Some(before)).as_bool() {
                let _ = SetForegroundWindow(before);
            }
            let then = with_dock(|dock| dock.command(command.0 as usize)).flatten();
            if let Some(values) = with_dock(|dock| dock.values()) {
                prefs::show(values);
            }
            return then;
        }
        Then::OwnMenu(menu, window, at) => {
            let mut cursor = POINT::default();
            let _ = GetCursorPos(&mut cursor);
            if let Some(bar) = with_dock(|dock| dock.bar.as_ref().and_then(|bar| bar.place())).flatten() {
                cursor.y = bar.bottom;
            }
            let _ = SetForegroundWindow(hwnd);
            let command = TrackPopupMenu(
                menu,
                TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY | TPM_TOPALIGN,
                at.unwrap_or(cursor.x),
                cursor.y,
                None,
                hwnd,
                None,
            );
            let _ = DestroyMenu(menu);
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            with_dock(|dock| dock.menu_open = false);
            if IsWindow(Some(window)).as_bool() {
                let _ = SetForegroundWindow(window);
                // The window hears what was chosen as if from its own menu.
                if command.0 != 0 {
                    let _ = PostMessageW(Some(window), WM_COMMAND, WPARAM(command.0 as usize), LPARAM(0));
                }
            }
        }
        Then::Keys(window, keys) => {
            if IsWindow(Some(window)).as_bool() {
                let _ = SetForegroundWindow(window);
                apps::press(&keys);
            }
        }
        Then::Zoom(window) => apps::zoom(window),
        Then::Open(id) => apps::start(&id),
        Then::Forward(window) => {
            // A window in the dock comes out of it the way it went in.
            motion::bring_back(window);
            apps::bring_forward(window);
        }
        Then::Minimize(windows) => windows.into_iter().for_each(|window| apps::minimize(window)),
        Then::Close(windows) => windows.into_iter().for_each(|window| apps::close(window)),
        Then::StartMenu => apps::press_windows_key(None),
        Then::Launchpad => {
            let dock = with_dock(|dock| {
                dock.measure();
                let look = launch::Look { dark: dock.dark, scale: dock.scale, glass: dock.settings.glass, free: dock.free };
                (dock.compositor.clone(), dock.painter.clone(), look)
            });
            if let Some((compositor, painter, look)) = dock {
                mission::discard();
                launch::toggle(&compositor, painter, look);
            }
        }
        Then::MissionControl => {
            let dock = with_dock(|dock| {
                dock.measure();
                dock.unpeek();
                let look = mission::Look {
                    dark: dock.dark,
                    scale: dock.scale,
                    screen: dock.screen,
                    room: dock.free,
                    above: [dock.hwnd, dock.bar.as_ref().map_or(HWND::default(), |bar| bar.window())],
                    slow: settings::motion_slow(),
                };
                let windows: Vec<HWND> = dock.items.iter().flat_map(|item| item.windows.iter().copied()).collect();
                (dock.compositor.clone(), dock.painter.clone(), look, windows)
            });
            if let Some((compositor, painter, look, windows)) = dock {
                launch::discard();
                mission::toggle(&compositor, painter, look, &apps::stacked(&windows));
            }
        }
        Then::WindowsKey(key) => apps::press_windows_key(Some(key)),
        Then::Icon(key, right, second) => tray::click(key, right, second),
        Then::Language(window, layout) => {
            language::switch(window, layout);
            // The bar shows it once the app has taken it up.
            SetTimer(Some(hwnd), TIMER_LOOK, LANGUAGE_AFTER, None);
        }
        Then::Lock => {
            let _ = LockWorkStation();
        }
        Then::Ask(question, arguments) => {
            let answer = MessageBoxW(
                None,
                &HSTRING::from(question),
                w!("MacOS Interface"),
                MB_YESNO | MB_ICONQUESTION | MB_TOPMOST,
            );
            if answer == IDYES {
                apps::run("shutdown.exe", arguments);
            }
        }
        Then::EmptyBin => apps::empty_bin(hwnd),
        Then::Visible(visible) => {
            let _ = ShowWindow(hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
        Then::Settings(values, dark, scale) => {
            match prefs::open(values, dark, scale, settings_changed) {
                // Sliders rebuild the dock at every step; keeping the icons
                // at hand makes that quick.
                Ok(()) => {
                    with_dock(|dock| dock.scene.keep_icons(true));
                }
                Err(error) => note(&format!("{error:?}")),
            }
        }
        Then::Quit => {
            let _ = DestroyWindow(hwnd);
        }
    }
    None
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        // A click on the dock must not take the keyboard from the app in use.
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_INPUT => {
            if language::may_have_switched(lparam) {
                SetTimer(Some(hwnd), TIMER_LANGUAGE, LANGUAGE_SOON, None);
            }
            return DefWindowProcW(hwnd, message, wparam, lparam);
        }
        WM_DESTROY => {
            with_dock(|dock| dock.shut_down());
            PostQuitMessage(0);
            return LRESULT(0);
        }
        WM_MOUSEMOVE | WM_MOUSELEAVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONUP | WM_TRAY
        | WM_HOTKEY | WM_SHOW | WM_BAR | WM_REPAINT | WM_ICONS | WM_TIMER | WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE
        | WM_ENDSESSION => {}
        _ if message != 0 && (message == SHELL_CHANGED.get() || message == SHELL_RESTARTED.get()) => {}
        _ => return DefWindowProcW(hwnd, message, wparam, lparam),
    }

    let ready = DOCK.with(|dock| dock.try_borrow().map(|dock| dock.is_some()));
    let mut then = match ready {
        Ok(true) => with_dock(|dock| dock.handle(message, wparam, lparam)).flatten(),
        Ok(false) => None,
        // The dock is in the middle of something; take this up afterwards.
        Err(_) => {
            let _ = PostMessageW(Some(hwnd), message, wparam, lparam);
            None
        }
    };
    while let Some(step) = then {
        then = carry_out(hwnd, step);
    }
    LRESULT(0)
}
