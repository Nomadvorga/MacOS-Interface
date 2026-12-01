//! Windows move the way they do on a Mac: a new window grows out of its
//! own middle, a window put away pours into its icon in the dock like a
//! genie and pours back out when it is wanted again, and a window that
//! fills the screen grows into it.
//!
//! No other program's drawing is touched for this. While a window moves, a
//! see-through window of this program's lies over the screen and holds
//! Windows' own live picture of that window, the kind the taskbar shows in
//! its previews, cut into strips for the genie. The window itself is made
//! see-through meanwhile. Windows' compositor draws the pictures; this
//! program only says where they go, once for every frame of the half second
//! a motion lasts at most.
//!
//! All of it runs on a thread of its own, which sleeps until a window
//! opens, is put away, comes back or changes its size.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::io::Write;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::sync::{mpsc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    GetLastError, SetLastError, COLORREF, HANDLE, HWND, LPARAM, LRESULT, RECT, WIN32_ERROR, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DwmFlush, DwmGetWindowAttribute, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail,
    DwmUnregisterThumbnail, DwmUpdateThumbnailProperties, DWMWA_CLOAKED,
    DWMWA_EXTENDED_FRAME_BOUNDS, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY,
    DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromRect, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentProcessId, Sleep};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetAncestor,
    GetForegroundWindow, GetLayeredWindowAttributes, GetMessageW, GetSystemMetrics, GetWindow,
    GetWindowLongPtrW, GetWindowPlacement, GetWindowThreadProcessId, IsHungAppWindow, IsIconic,
    IsWindow, IsWindowVisible, IsZoomed, PeekMessageW, PostMessageW, PostQuitMessage,
    RegisterClassW, SendMessageTimeoutW, SetLayeredWindowAttributes, SetPropW, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, SystemParametersInfoW, ANIMATIONINFO, EVENT_OBJECT_LOCATIONCHANGE,
    EVENT_OBJECT_SHOW, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND,
    EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZESTART, GA_ROOT,
    GWL_EXSTYLE, GWL_STYLE, GW_OWNER, LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, MSG, PM_REMOVE,
    SMTO_ABORTIFHUNG, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN, SPI_GETANIMATION, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE,
    SW_SHOWMINIMIZED, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WINDOWPLACEMENT,
    WINEVENT_OUTOFCONTEXT, WM_APP, WM_CLOSE, WM_DESTROY, WM_QUIT, WNDCLASSW, WPF_RESTORETOMAXIMIZED,
    WS_CAPTION, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::flight::{self, Area, Genie};
use crate::settings;

const CLASS: PCWSTR = w!("MacOSInterfaceMotion");
const NOTES_FILE: &str = "macos-interface-motion.txt";
/// From the dock: this window, which is in the dock, is about to be
/// brought back. Answers 1 when its picture is ready to pour out.
const WM_BRING_BACK: u32 = WM_APP + 1;
/// How long a window that was made ready to come back may take to appear
/// before it is given up on and shown as it is.
const PATIENCE: Duration = Duration::from_millis(900);
/// Windows' own showing of a window takes this long at most; a window's
/// picture stays over it until then, so that none of it is seen.
const WINDOWS_OWN: Duration = Duration::from_millis(400);
/// The picture stays over a window this long after the window itself is
/// shown again, which is a few frames.
const SETTLING: Duration = Duration::from_millis(50);
/// Windows smaller than this are not worth a motion.
const SMALLEST: f32 = 120.0;
/// Placing all the strips of a genie may take this long for each frame, in
/// millionths of a millisecond. A slower computer gets fewer strips, which
/// makes the sides rougher, rather than fewer frames.
const STRIPS_BUDGET: u32 = 2_500_000;
const FEWEST_STRIPS: u32 = 40;
/// With this many windows on their way, another one takes the plain way.
const CROWD: usize = 2;
const NOWHERE: Area = Area { left: 0.0, top: 0.0, right: 0.0, bottom: 0.0 };

/// What the dock and the motions' thread both know.
struct Shared {
    genie: bool,
    /// How many times slower than usual everything moves.
    slow: f32,
    noting: bool,
    /// Each open window with the place of its icon on the screen.
    icons: Vec<(isize, Area)>,
    /// Where a window without an icon goes.
    dock: Area,
    /// The dock's window, which the pictures pass behind.
    below: isize,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared {
    genie: true,
    slow: 1.0,
    noting: false,
    icons: Vec::new(),
    dock: NOWHERE,
    below: 0,
});
/// The windows that are see-through right now.
static SEE_THROUGH: Mutex<Vec<isize>> = Mutex::new(Vec::new());
static OVERLAY: AtomicIsize = AtomicIsize::new(0);
/// How long placing one strip of the genie took in the last one, in
/// millionths of a millisecond; 0 before the first genie.
static STRIP_COST: AtomicU32 = AtomicU32::new(0);
static THREAD: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

thread_local! {
    static WORKER: RefCell<Option<Worker>> = const { RefCell::new(None) };
}

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Starts moving windows. `dock` is the dock's window.
pub fn start(dock: HWND, genie: bool) {
    let mut thread = held(&THREAD);
    if thread.is_some() {
        return;
    }
    {
        let mut shared = held(&SHARED);
        shared.genie = genie;
        shared.below = dock.0 as isize;
        shared.slow = settings::motion_slow();
        shared.noting = settings::motion_notes();
    }
    let (ready, wait) = mpsc::channel();
    *thread = Some(std::thread::spawn(move || unsafe { work(ready) }));
    let _ = wait.recv_timeout(Duration::from_secs(2));
}

/// Stops moving windows; every window is shown as it is.
pub fn stop() {
    let Some(thread) = held(&THREAD).take() else { return };
    let overlay = OVERLAY.swap(0, Ordering::SeqCst);
    if overlay != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(overlay as *mut c_void)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
    let _ = thread.join();
}

/// Whether windows put away pour into the dock or shrink into it.
pub fn choose(genie: bool) {
    held(&SHARED).genie = genie;
}

/// Where each open window's icon is on the screen, and where a window
/// without one goes.
pub fn aim(icons: Vec<(isize, Area)>, dock: Area) {
    let mut shared = held(&SHARED);
    shared.icons = icons;
    shared.dock = dock;
}

/// To be called just before a window that is in the dock is brought back,
/// so that it pours out of its icon instead of just appearing.
pub unsafe fn bring_back(hwnd: HWND) {
    let overlay = OVERLAY.load(Ordering::SeqCst);
    if overlay == 0 || !IsIconic(hwnd).as_bool() {
        return;
    }
    let mut ready = 0usize;
    SendMessageTimeoutW(
        HWND(overlay as *mut c_void),
        WM_BRING_BACK,
        WPARAM(hwnd.0 as usize),
        LPARAM(0),
        SMTO_ABORTIFHUNG,
        300,
        Some(&mut ready),
    );
}

/// Shows every window that is see-through because of a motion. For when
/// the program is about to end without tidying up.
pub fn rescue() {
    let windows = std::mem::take(&mut *held(&SEE_THROUGH));
    for window in windows {
        unsafe { put_back(HWND(window as *mut c_void)) };
    }
    settings::remember_see_through(&[]);
}

/// Writes down what the motions do, when asked to in the registry.
fn note(text: impl FnOnce() -> String) {
    if !held(&SHARED).noting {
        return;
    }
    static BEGAN: Mutex<Option<Instant>> = Mutex::new(None);
    let since = held(&BEGAN).get_or_insert_with(Instant::now).elapsed().as_millis();
    let Ok(program) = std::env::current_exe() else { return };
    let file = std::fs::OpenOptions::new().create(true).append(true).open(program.with_file_name(NOTES_FILE));
    if let Ok(mut file) = file {
        let _ = writeln!(file, "{since} ms: {}", text());
    }
}

fn area(rect: RECT) -> Area {
    Area { left: rect.left as f32, top: rect.top as f32, right: rect.right as f32, bottom: rect.bottom as f32 }
}

/// What can be seen of a window on the screen, without the unseen border
/// Windows keeps around it for resizing.
pub(crate) unsafe fn frame_of(hwnd: HWND) -> Option<Area> {
    let mut frame = RECT::default();
    DwmGetWindowAttribute(
        hwnd,
        DWMWA_EXTENDED_FRAME_BOUNDS,
        &raw mut frame as *mut c_void,
        size_of::<RECT>() as u32,
    )
    .ok()?;
    (frame.right > frame.left && frame.bottom > frame.top).then(|| area(frame))
}

unsafe fn screen_of(place: &RECT) -> Option<MONITORINFO> {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    GetMonitorInfoW(MonitorFromRect(place, MONITOR_DEFAULTTONEAREST), &mut info).as_bool().then_some(info)
}

/// Where a window in the dock was before it went there, as well as Windows
/// remembers it. `size` is the size of its picture.
unsafe fn place_before(hwnd: HWND, size: (i32, i32)) -> Option<Area> {
    let mut placement = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    GetWindowPlacement(hwnd, &mut placement).ok()?;
    let screen = screen_of(&placement.rcNormalPosition)?;
    if placement.showCmd == SW_SHOWMINIMIZED.0 as u32 && placement.flags.contains(WPF_RESTORETOMAXIMIZED) {
        return Some(area(screen.rcWork));
    }
    // Windows keeps this place counted from the corner of the screen's
    // free part, and with the unseen border around the window.
    let normal = placement.rcNormalPosition;
    let left = normal.left + screen.rcWork.left - screen.rcMonitor.left;
    let top = normal.top + screen.rcWork.top - screen.rcMonitor.top;
    let left = left + ((normal.right - normal.left) - size.0) / 2;
    Some(Area { left: left as f32, top: top as f32, right: (left + size.0) as f32, bottom: (top + size.1) as f32 })
}

/// Whether a window covers its whole screen, as games and films do. Those
/// are left alone.
unsafe fn fills_screen(frame: &Area) -> bool {
    let place = RECT {
        left: frame.left as i32,
        top: frame.top as i32,
        right: frame.right as i32,
        bottom: frame.bottom as i32,
    };
    screen_of(&place).is_some_and(|screen| {
        let screen = screen.rcMonitor;
        place.left <= screen.left && place.top <= screen.top && place.right >= screen.right && place.bottom >= screen.bottom
    })
}

/// Whether this is a window of another program that stands on the screen
/// on its own, the kind that has a place in the dock.
unsafe fn stands_alone(hwnd: HWND) -> bool {
    if !IsWindow(Some(hwnd)).as_bool() || !IsWindowVisible(hwnd).as_bool() || GetAncestor(hwnd, GA_ROOT) != hwnd {
        return false;
    }
    let mut process = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut process));
    if process == GetCurrentProcessId() {
        return false;
    }
    let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
    if style & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0 {
        return false;
    }
    if GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| !owner.is_invalid()) {
        return false;
    }
    let mut cloaked = 0u32;
    let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &raw mut cloaked as *mut c_void, size_of::<u32>() as u32);
    cloaked == 0
}

/// Whether Windows itself animates windows that are put away and brought
/// back, which the user can switch off.
unsafe fn windows_animates() -> bool {
    let mut info = ANIMATIONINFO { cbSize: size_of::<ANIMATIONINFO>() as u32, iMinAnimate: 0 };
    let asked = SystemParametersInfoW(
        SPI_GETANIMATION,
        size_of::<ANIMATIONINFO>() as u32,
        Some(&raw mut info as *mut c_void),
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
    );
    asked.is_ok() && info.iMinAnimate != 0
}

/// Makes a window see-through, so that only its moving picture is seen.
/// Windows that are already drawn in that special way are left alone, as
/// are windows that do not answer and windows this program may not touch.
unsafe fn hide(hwnd: HWND) -> bool {
    if IsHungAppWindow(hwnd).as_bool() {
        return false;
    }
    let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
    if style as u32 & WS_EX_LAYERED.0 != 0 {
        return false;
    }
    SetLastError(WIN32_ERROR(0));
    if SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | WS_EX_LAYERED.0 as isize) == 0 && GetLastError().0 != 0 {
        return false;
    }
    if SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA).is_err() {
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style);
        return false;
    }
    let mut hidden = held(&SEE_THROUGH);
    hidden.push(hwnd.0 as isize);
    settings::remember_see_through(&hidden);
    true
}

/// Whether a window is see-through the way `hide` makes it.
unsafe fn hidden(hwnd: HWND) -> bool {
    let (mut key, mut alpha, mut flags) = (COLORREF(0), 255u8, LAYERED_WINDOW_ATTRIBUTES_FLAGS(0));
    IsWindow(Some(hwnd)).as_bool()
        && GetLayeredWindowAttributes(hwnd, Some(&mut key), Some(&mut alpha), Some(&mut flags)).is_ok()
        && flags.contains(LWA_ALPHA)
        && alpha == 0
}

/// Makes a window solid again, unless its own program has meanwhile
/// taken up drawing it in the special way itself, which is then its
/// business.
unsafe fn put_back(hwnd: HWND) {
    if !hidden(hwnd) {
        return;
    }
    let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
    let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style & !(WS_EX_LAYERED.0 as isize));
}

unsafe fn show(hwnd: HWND) {
    put_back(hwnd);
    let mut hidden = held(&SEE_THROUGH);
    hidden.retain(|&window| window != hwnd.0 as isize);
    settings::remember_see_through(&hidden);
}

/// Shows the windows a copy of this program left see-through when it was
/// ended in the middle of a motion.
unsafe fn show_leftovers() {
    for window in settings::see_through() {
        put_back(HWND(window as *mut c_void));
    }
    settings::remember_see_through(&[]);
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Open,
    /// Into the dock.
    Away,
    /// Out of the dock.
    Back,
    /// From one size to another.
    Zoom,
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    /// Ready to come out of the dock as soon as the window is back on the
    /// screen; given up on at this time.
    Waiting(Instant),
    Flying,
    /// The window itself is shown again, and its picture stays over it
    /// until this time.
    Landed(Instant),
    Over,
}

/// One window on its way.
struct Flight {
    hwnd: HWND,
    kind: Kind,
    stage: Stage,
    began: Instant,
    /// Seconds from start to end.
    lasts: f32,
    /// How far along it started, for a window that turns round on its way
    /// into the dock.
    head: f32,
    /// The window's frame on the screen: where it ends up, or for a window
    /// going into the dock, where it starts.
    window: Area,
    /// Where a window that changes its size started.
    from: Area,
    icon: Area,
    genie: bool,
    /// The size of the window's picture.
    size: (i32, i32),
    /// The window's picture, whole or one piece for each strip.
    pictures: Vec<isize>,
    /// Which of them are shown right now.
    shown: Vec<bool>,
    /// The window itself is see-through meanwhile.
    see_through: bool,
    /// How many times its picture was placed, and how long that took
    /// altogether.
    frames: u32,
    spent: Duration,
}

impl Flight {
    fn done(&self, now: Instant, slow: f32) -> f32 {
        (self.head + now.saturating_duration_since(self.began).as_secs_f32() / (self.lasts * slow)).min(1.0)
    }

    unsafe fn place(&mut self, index: usize, rows: Option<(i32, i32)>, to: (i32, i32, i32, i32), solid: f32, origin: (i32, i32)) {
        let mut flags = DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY;
        let mut source = RECT::default();
        if let Some((from, until)) = rows {
            flags |= DWM_TNP_RECTSOURCE;
            source = RECT { left: 0, top: from, right: self.size.0, bottom: until };
        }
        let properties = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: flags,
            rcDestination: RECT {
                left: to.0 - origin.0,
                top: to.1 - origin.1,
                right: to.2 - origin.0,
                bottom: to.3 - origin.1,
            },
            rcSource: source,
            opacity: (solid.clamp(0.0, 1.0) * 255.0).round() as u8,
            fVisible: true.into(),
            fSourceClientAreaOnly: false.into(),
        };
        let _ = DwmUpdateThumbnailProperties(self.pictures[index], &properties);
        self.shown[index] = true;
    }

    unsafe fn conceal(&mut self, index: usize) {
        if !self.shown[index] {
            return;
        }
        let properties = DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_VISIBLE, fVisible: false.into(), ..Default::default() };
        let _ = DwmUpdateThumbnailProperties(self.pictures[index], &properties);
        self.shown[index] = false;
    }

    unsafe fn whole(&mut self, at: Area, solid: f32, origin: (i32, i32)) {
        let place = (at.left.round() as i32, at.top.round() as i32, at.right.round() as i32, at.bottom.round() as i32);
        if solid <= 0.0 || place.2 <= place.0 || place.3 <= place.1 {
            self.conceal(0);
        } else {
            self.place(0, None, place, solid, origin);
        }
    }

    /// Puts the window's picture where it belongs when the motion is this
    /// far along, from 0 to 1.
    unsafe fn draw(&mut self, done: f32, origin: (i32, i32)) {
        match self.kind {
            Kind::Open => {
                let (at, solid) = flight::opening(self.window, done);
                self.whole(at, solid, origin);
            }
            Kind::Zoom => self.whole(flight::zooming(self.from, self.window, done), 1.0, origin),
            Kind::Away | Kind::Back => {
                let time = if self.kind == Kind::Away { done } else { 1.0 - done };
                if !self.genie {
                    let (at, solid) = flight::scaling(self.window, self.icon, time);
                    self.whole(at, solid, origin);
                    return;
                }
                let genie = Genie::at(self.window, self.icon, time);
                let count = self.pictures.len();
                for index in 0..count {
                    let rows = (
                        (index as i64 * self.size.1 as i64 / count as i64) as i32,
                        ((index as i64 + 1) * self.size.1 as i64 / count as i64) as i32,
                    );
                    let place = genie.strip(index as f32 / count as f32, (index + 1) as f32 / count as f32);
                    match place {
                        Some(place) if rows.1 > rows.0 => self.place(index, Some(rows), place, 1.0, origin),
                        _ => self.conceal(index),
                    }
                }
            }
        }
    }

    unsafe fn show_window(&mut self) {
        if std::mem::take(&mut self.see_through) {
            show(self.hwnd);
        }
    }

    unsafe fn drop_pictures(&mut self) {
        for picture in self.pictures.drain(..) {
            let _ = DwmUnregisterThumbnail(picture);
        }
        self.shown.clear();
    }
}

struct Worker {
    overlay: HWND,
    /// Where the overlay's top left corner is on the screen.
    origin: (i32, i32),
    raised: bool,
    flights: Vec<Flight>,
    /// Where each window was last seen, which is where it starts from when
    /// it is put away.
    frames: HashMap<isize, Area>,
    /// The window in front and whether it fills the screen.
    front: Option<(isize, bool)>,
    /// What tells of the front window's moves.
    watch: isize,
    /// The user is dragging a window about.
    moving: bool,
    /// How many windows have opened, gone away, come back and zoomed.
    counts: [usize; 4],
}

impl Worker {
    /// Puts the overlay over all screens, just behind the dock.
    unsafe fn raise(&mut self) {
        if self.raised {
            return;
        }
        let (left, top) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        let (wide, tall) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
        // A line short of the whole screen, so that nothing takes it for a
        // game or a film and steps aside.
        self.origin = (left, top + 1);
        let below = HWND(held(&SHARED).below as *mut c_void);
        let _ = SetWindowPos(self.overlay, Some(below), left, top + 1, wide, tall - 1, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        self.raised = true;
    }

    unsafe fn rest(&mut self) {
        if self.raised && self.flights.is_empty() {
            let _ = ShowWindow(self.overlay, SW_HIDE);
            self.raised = false;
        }
    }

    /// Registers `count` pictures of a window with the overlay, and says
    /// how large the window's picture is.
    unsafe fn pictures(&mut self, hwnd: HWND, count: usize) -> Option<(Vec<isize>, (i32, i32))> {
        self.raise();
        let mut pictures = Vec::with_capacity(count);
        for _ in 0..count {
            match DwmRegisterThumbnail(self.overlay, hwnd) {
                Ok(picture) => pictures.push(picture),
                Err(_) => break,
            }
        }
        let size = pictures.first().and_then(|&picture| DwmQueryThumbnailSourceSize(picture).ok());
        match size {
            Some(size) if pictures.len() == count && size.cx > 0 && size.cy > 0 => Some((pictures, (size.cx, size.cy))),
            _ => {
                for picture in pictures {
                    let _ = DwmUnregisterThumbnail(picture);
                }
                None
            }
        }
    }

    fn flight(&self, hwnd: HWND, kind: Kind, window: Area, pictures: Vec<isize>, size: (i32, i32)) -> Flight {
        let shared = held(&SHARED);
        let icon = shared.icons.iter().find(|(window, _)| *window == hwnd.0 as isize).map_or(shared.dock, |(_, icon)| *icon);
        let genie = pictures.len() > 1;
        Flight {
            hwnd,
            kind,
            stage: Stage::Flying,
            began: Instant::now(),
            lasts: match kind {
                Kind::Open => flight::OPENING,
                Kind::Zoom => flight::ZOOMING,
                Kind::Away | Kind::Back if genie => flight::GENIE,
                Kind::Away | Kind::Back => flight::SCALING,
            },
            head: 0.0,
            window,
            from: window,
            icon,
            genie,
            size,
            shown: vec![false; pictures.len()],
            pictures,
            see_through: false,
            frames: 0,
            spent: Duration::ZERO,
        }
    }

    /// How many pictures a window on its way to or from the dock is cut
    /// into: strips for the genie, one for the plain way.
    fn pieces(&self, hwnd: HWND, window: &Area, tall: i32) -> usize {
        let shared = held(&SHARED);
        let icon = shared.icons.iter().find(|(window, _)| *window == hwnd.0 as isize).map_or(shared.dock, |(_, icon)| *icon);
        // The genie is for one window at a time; when many go at once, as
        // with Windows+M, the rest go the plain way.
        if !shared.genie || !Genie::fits(*window, icon) || self.flights.len() >= CROWD {
            return 1;
        }
        let floor = (icon.top + icon.bottom) / 2.0;
        let affordable = match STRIP_COST.load(Ordering::Relaxed) {
            0 => u32::MAX,
            cost => (STRIPS_BUDGET / cost).max(FEWEST_STRIPS),
        };
        flight::strips(floor - window.top).min(tall.max(2) as usize).min(affordable as usize)
    }

    /// Ends whatever motion a window is in, at once.
    unsafe fn cut_short(&mut self, hwnd: HWND) {
        while let Some(index) = self.flights.iter().position(|flight| flight.hwnd == hwnd) {
            let flight = self.flights.remove(index);
            self.finish(flight);
        }
    }

    unsafe fn finish(&mut self, mut flight: Flight) {
        flight.show_window();
        let pieces = flight.pictures.len();
        flight.drop_pictures();
        if flight.frames > 0 {
            let which = flight.kind as usize;
            self.counts[which] += 1;
            let name = [
                w!("MacOSInterface.Opened"),
                w!("MacOSInterface.PutAway"),
                w!("MacOSInterface.BroughtBack"),
                w!("MacOSInterface.Zoomed"),
            ][which];
            let _ = SetPropW(self.overlay, name, Some(HANDLE(self.counts[which] as *mut c_void)));
        }
        if flight.kind != Kind::Away && !IsIconic(flight.hwnd).as_bool() {
            if let Some(frame) = frame_of(flight.hwnd) {
                self.frames.insert(flight.hwnd.0 as isize, frame);
            }
        }
        if flight.genie && flight.frames > 0 {
            let strip = flight.spent.as_nanos() / flight.frames as u128 / pieces.max(1) as u128;
            STRIP_COST.store((strip as u32).max(1), Ordering::Relaxed);
        }
        note(|| {
            let each = flight.spent.as_secs_f32() * 1000.0 / flight.frames.max(1) as f32;
            format!("{:?} of {:?} over after {} frame(s), {each:.2} ms of work for each", flight.kind, flight.hwnd.0, flight.frames)
        });
    }

    /// A window has appeared on the screen.
    unsafe fn appeared(&mut self, hwnd: HWND) {
        if self.flights.iter().any(|flight| flight.hwnd == hwnd) || !stands_alone(hwnd) || IsIconic(hwnd).as_bool() {
            return;
        }
        // Only windows with a title bar: splash screens, games and other
        // bare windows are left alone.
        if GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & WS_CAPTION.0 != WS_CAPTION.0 {
            return;
        }
        let Some(frame) = frame_of(hwnd) else { return };
        if frame.width() < SMALLEST || frame.height() < SMALLEST || fills_screen(&frame) {
            return;
        }
        self.frames.insert(hwnd.0 as isize, frame);
        let Some((pictures, size)) = self.pictures(hwnd, 1) else {
            self.rest();
            return;
        };
        let mut flight = self.flight(hwnd, Kind::Open, frame, pictures, size);
        if !hide(hwnd) {
            note(|| format!("{:?} opened but cannot be made see-through", hwnd.0));
            flight.drop_pictures();
            self.rest();
            return;
        }
        flight.see_through = true;
        note(|| format!("{:?} opens at {frame:?}", hwnd.0));
        self.flights.push(flight);
    }

    /// A window is going into the dock.
    unsafe fn put_away(&mut self, hwnd: HWND) {
        self.cut_short(hwnd);
        if !stands_alone(hwnd) {
            self.rest();
            return;
        }
        // One picture first, to learn how large the window was.
        let Some((first, size)) = self.pictures(hwnd, 1) else {
            self.rest();
            return;
        };
        let known = self.frames.get(&(hwnd.0 as isize)).copied().filter(|frame| {
            (frame.width() - size.0 as f32).abs() < 3.0 && (frame.height() - size.1 as f32).abs() < 3.0
        });
        let window = match known.or_else(|| place_before(hwnd, size)) {
            Some(window) if window.width() >= SMALLEST && window.height() >= SMALLEST && !fills_screen(&window) => window,
            _ => {
                let _ = DwmUnregisterThumbnail(first[0]);
                self.rest();
                return;
            }
        };
        let pieces = self.pieces(hwnd, &window, size.1);
        let mut pictures = first;
        if pieces > 1 {
            match self.pictures(hwnd, pieces - 1) {
                Some((more, _)) => pictures.extend(more),
                None => {
                    let _ = DwmUnregisterThumbnail(pictures[0]);
                    self.rest();
                    return;
                }
            }
        }
        let mut flight = self.flight(hwnd, Kind::Away, window, pictures, size);
        flight.draw(0.0, self.origin);
        // Windows' own shrinking of the window would show from under its
        // picture. The picture is in place first, so nothing is seen of it
        // before the window is see-through.
        if windows_animates() {
            if !hide(hwnd) {
                note(|| format!("{:?} went away but cannot be made see-through", hwnd.0));
                flight.drop_pictures();
                self.rest();
                return;
            }
            flight.see_through = true;
        }
        note(|| format!("{:?} goes away from {window:?} to {:?} in {} piece(s)", hwnd.0, flight.icon, flight.pictures.len()));
        self.flights.push(flight);
    }

    /// The dock is about to bring a window back out of itself. Returns
    /// whether the window's picture is ready to pour out.
    unsafe fn bring_back(&mut self, hwnd: HWND) -> bool {
        if !IsIconic(hwnd).as_bool() || !stands_alone(hwnd) {
            return false;
        }
        let slow = held(&SHARED).slow;
        let now = Instant::now();
        // A window still on its way into the dock turns round where it is.
        let turning = self.flights.iter().position(|flight| flight.hwnd == hwnd && flight.kind == Kind::Away && flight.stage == Stage::Flying);
        if let Some(index) = turning {
            let flight = &mut self.flights[index];
            if flight.see_through || hide(hwnd) {
                flight.see_through = true;
                flight.head = 1.0 - flight.done(now, slow);
                flight.kind = Kind::Back;
                flight.stage = Stage::Waiting(now + PATIENCE);
                note(|| format!("{:?} turns round at {}", hwnd.0, flight.head));
                return true;
            }
        }
        self.cut_short(hwnd);
        let Some((first, size)) = self.pictures(hwnd, 1) else {
            self.rest();
            return false;
        };
        let known = self.frames.get(&(hwnd.0 as isize)).copied();
        let Some(window) = known.or_else(|| place_before(hwnd, size)).filter(|window| !fills_screen(window)) else {
            let _ = DwmUnregisterThumbnail(first[0]);
            self.rest();
            return false;
        };
        let pieces = self.pieces(hwnd, &window, size.1);
        let mut pictures = first;
        if pieces > 1 {
            match self.pictures(hwnd, pieces - 1) {
                Some((more, _)) => pictures.extend(more),
                None => {
                    let _ = DwmUnregisterThumbnail(pictures[0]);
                    self.rest();
                    return false;
                }
            }
        }
        let mut flight = self.flight(hwnd, Kind::Back, window, pictures, size);
        if !hide(hwnd) {
            note(|| format!("{:?} comes back but cannot be made see-through", hwnd.0));
            flight.drop_pictures();
            self.rest();
            return false;
        }
        flight.see_through = true;
        flight.stage = Stage::Waiting(now + PATIENCE);
        note(|| format!("{:?} is ready to come back to {window:?} in {} piece(s)", hwnd.0, flight.pictures.len()));
        self.flights.push(flight);
        true
    }

    /// A window is back on the screen from the dock.
    unsafe fn came_back(&mut self, hwnd: HWND) {
        let frame = frame_of(hwnd);
        let waiting = self.flights.iter_mut().find(|flight| flight.hwnd == hwnd && flight.kind == Kind::Back);
        match waiting {
            Some(flight) if matches!(flight.stage, Stage::Waiting(_)) => {
                if let Some(frame) = frame {
                    flight.window = frame;
                }
                flight.began = Instant::now();
                flight.stage = Stage::Flying;
                note(|| format!("{:?} comes back to {:?}", hwnd.0, flight.window));
            }
            Some(_) => {}
            // Brought back by something other than the dock: Windows shows
            // it in its own way.
            None => self.cut_short(hwnd),
        }
        if let Some(frame) = frame {
            self.frames.insert(hwnd.0 as isize, frame);
        }
    }

    /// Another window is in front now. Only the window in front is
    /// watched for changes of its size.
    unsafe fn front_changed(&mut self, hwnd: HWND) {
        if self.front.is_some_and(|(front, _)| front == hwnd.0 as isize) {
            return;
        }
        self.unwatch();
        self.front = None;
        if !stands_alone(hwnd) {
            return;
        }
        let mut process = 0u32;
        let thread = GetWindowThreadProcessId(hwnd, Some(&mut process));
        let watch = SetWinEventHook(
            EVENT_OBJECT_LOCATIONCHANGE,
            EVENT_OBJECT_LOCATIONCHANGE,
            None,
            Some(heard),
            process,
            thread,
            WINEVENT_OUTOFCONTEXT,
        );
        self.watch = watch.0 as isize;
        self.front = Some((hwnd.0 as isize, IsZoomed(hwnd).as_bool()));
        if !IsIconic(hwnd).as_bool() {
            if let Some(frame) = frame_of(hwnd) {
                self.frames.insert(hwnd.0 as isize, frame);
            }
        }
        if self.frames.len() > 64 {
            self.frames.retain(|&window, _| IsWindow(Some(HWND(window as *mut c_void))).as_bool());
        }
    }

    unsafe fn unwatch(&mut self) {
        let watch = std::mem::take(&mut self.watch);
        if watch != 0 {
            let _ = UnhookWinEvent(HWINEVENTHOOK(watch as *mut c_void));
        }
    }

    /// The window in front has moved or changed its size.
    unsafe fn moved(&mut self, hwnd: HWND) {
        let Some((front, was_zoomed)) = self.front else { return };
        // While the user drags it about, where it is matters only at the end.
        if front != hwnd.0 as isize || self.moving || IsIconic(hwnd).as_bool() {
            return;
        }
        let zoomed = IsZoomed(hwnd).as_bool();
        self.front = Some((front, zoomed));
        let Some(now) = frame_of(hwnd) else { return };
        let flying = self.flights.iter().any(|flight| flight.hwnd == hwnd);
        let before = self.frames.get(&front).copied();
        if !flying {
            self.frames.insert(front, now);
        }
        // Filling the screen and going back to its size, by its button, a
        // double click on its title or the keyboard; not by dragging.
        let Some(before) = before else { return };
        if zoomed == was_zoomed || flying || before == now {
            return;
        }
        self.zoom(hwnd, before, now);
    }

    unsafe fn zoom(&mut self, hwnd: HWND, from: Area, to: Area) {
        // Windows shows the change in its own way at once. With its own
        // animation that starts where the picture starts; without, the
        // window would be seen at its new size for a moment first.
        if !windows_animates() || fills_screen(&to) || fills_screen(&from) {
            return;
        }
        let Some((pictures, size)) = self.pictures(hwnd, 1) else {
            self.rest();
            return;
        };
        let mut flight = self.flight(hwnd, Kind::Zoom, to, pictures, size);
        flight.from = from;
        flight.draw(0.0, self.origin);
        if !hide(hwnd) {
            flight.drop_pictures();
            self.rest();
            return;
        }
        flight.see_through = true;
        note(|| format!("{:?} zooms from {from:?} to {to:?}", hwnd.0));
        self.flights.push(flight);
    }

    unsafe fn event(&mut self, event: u32, hwnd: HWND) {
        match event {
            EVENT_OBJECT_SHOW => self.appeared(hwnd),
            EVENT_SYSTEM_MINIMIZESTART => self.put_away(hwnd),
            EVENT_SYSTEM_MINIMIZEEND => self.came_back(hwnd),
            EVENT_SYSTEM_FOREGROUND => self.front_changed(hwnd),
            EVENT_SYSTEM_MOVESIZESTART => self.moving = true,
            EVENT_SYSTEM_MOVESIZEEND => {
                self.moving = false;
                if let Some(frame) = frame_of(hwnd).filter(|_| !IsIconic(hwnd).as_bool()) {
                    self.frames.insert(hwnd.0 as isize, frame);
                }
                if let Some((front, zoomed)) = &mut self.front {
                    if *front == hwnd.0 as isize {
                        *zoomed = IsZoomed(hwnd).as_bool();
                    }
                }
            }
            EVENT_OBJECT_LOCATIONCHANGE => self.moved(hwnd),
            _ => {}
        }
    }

    /// Moves every picture on to where it belongs now.
    unsafe fn step(&mut self) {
        let now = Instant::now();
        let slow = held(&SHARED).slow;
        let origin = self.origin;
        for flight in &mut self.flights {
            if !IsWindow(Some(flight.hwnd)).as_bool() {
                flight.stage = Stage::Over;
                continue;
            }
            match flight.stage {
                Stage::Waiting(until) => {
                    if now >= until {
                        flight.stage = Stage::Over;
                    }
                }
                Stage::Flying => {
                    let done = flight.done(now, slow);
                    // A window may still be finding its place as it opens.
                    if flight.kind != Kind::Away && !IsIconic(flight.hwnd).as_bool() {
                        if let Some(frame) = frame_of(flight.hwnd) {
                            flight.window = frame;
                        }
                    }
                    flight.draw(done, origin);
                    flight.frames += 1;
                    flight.spent += now.elapsed();
                    if done >= 1.0 {
                        flight.stage = match flight.kind {
                            Kind::Away => Stage::Over,
                            _ => {
                                flight.show_window();
                                Stage::Landed((now + SETTLING).max(flight.began + WINDOWS_OWN))
                            }
                        };
                    }
                }
                Stage::Landed(until) => {
                    if now >= until {
                        flight.stage = Stage::Over;
                    }
                }
                Stage::Over => {}
            }
        }
        while let Some(index) = self.flights.iter().position(|flight| flight.stage == Stage::Over) {
            let flight = self.flights.remove(index);
            self.finish(flight);
        }
        self.rest();
    }

    unsafe fn end(&mut self) {
        self.unwatch();
        while let Some(flight) = self.flights.pop() {
            self.finish(flight);
        }
        self.rest();
    }
}

/// Runs `work` on the motions unless they are in the middle of something
/// further up the call stack, which happens when Windows calls back into
/// this thread while it waits for another program's window.
fn with_worker<T>(work: impl FnOnce(&mut Worker) -> T) -> Option<T> {
    WORKER.with(|worker| worker.try_borrow_mut().ok().and_then(|mut worker| worker.as_mut().map(work)))
}

unsafe extern "system" fn heard(
    _watch: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    // Only whole windows, not the things inside them or the pointer.
    if object != 0 || child != 0 || hwnd.is_invalid() {
        return;
    }
    with_worker(|worker| worker.event(event, hwnd));
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_BRING_BACK => {
            let ready = with_worker(|worker| worker.bring_back(HWND(wparam.0 as *mut c_void)));
            LRESULT(ready.unwrap_or(false) as isize)
        }
        WM_CLOSE => {
            with_worker(|worker| worker.end());
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

unsafe fn work(ready: mpsc::Sender<()>) {
    show_leftovers();
    let instance = GetModuleHandleW(None).unwrap_or_default();
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: instance.into(),
        lpszClassName: CLASS,
        ..Default::default()
    };
    RegisterClassW(&class);
    // Nothing of this window is seen but the pictures it holds, and clicks
    // go through it to whatever is behind.
    let overlay = CreateWindowExW(
        WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
        CLASS,
        w!("Window Motion"),
        WS_POPUP,
        0,
        0,
        0,
        0,
        None,
        None,
        Some(instance.into()),
        None,
    );
    let Ok(overlay) = overlay else {
        let _ = ready.send(());
        return;
    };
    let _ = SetLayeredWindowAttributes(overlay, COLORREF(0), 255, LWA_ALPHA);

    let watch = |from: u32, to: u32| SetWinEventHook(from, to, None, Some(heard), 0, 0, WINEVENT_OUTOFCONTEXT);
    let watches = [
        watch(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW),
        watch(EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
        watch(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
        watch(EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND),
    ];
    WORKER.set(Some(Worker {
        overlay,
        origin: (0, 0),
        raised: false,
        flights: Vec::new(),
        frames: HashMap::new(),
        front: None,
        watch: 0,
        moving: false,
        counts: [0; 4],
    }));
    OVERLAY.store(overlay.0 as isize, Ordering::SeqCst);
    with_worker(|worker| worker.front_changed(GetForegroundWindow()));
    let _ = ready.send(());

    let mut message = MSG::default();
    'life: loop {
        let flying = WORKER.with_borrow(|worker| worker.as_ref().is_some_and(|worker| !worker.flights.is_empty()));
        if flying {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                if message.message == WM_QUIT {
                    break 'life;
                }
                DispatchMessageW(&message);
            }
            with_worker(|worker| worker.step());
            // Once per frame of the screen, whatever its rate.
            if DwmFlush().is_err() {
                Sleep(8);
            }
        } else {
            if GetMessageW(&mut message, None, 0, 0).0 <= 0 {
                break;
            }
            DispatchMessageW(&message);
        }
    }

    for watch in watches {
        let _ = UnhookWinEvent(watch);
    }
    if let Some(mut worker) = WORKER.take() {
        worker.end();
    }
    OVERLAY.store(0, Ordering::SeqCst);
}
