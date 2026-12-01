//! Mission Control: every open window made smaller and set out side by
//! side over the desktop, to pick one from.
//!
//! Two windows of this program's do it. The lower one covers the screen
//! behind the dock and the menu bar, and holds Windows' own live pictures of the
//! desktop and of every window, the kind the taskbar shows in its
//! previews; this program only says where they go, once for every frame
//! of the third of a second they take to fly apart or back. The upper one
//! covers the free part of the screen, shows what the pointer is on and takes the mouse and the keyboard. The
//! windows themselves stay where they are, behind the picture of the
//! desktop.

use std::cell::RefCell;
use std::ffi::c_void;
use std::rc::Rc;
use std::time::Instant;

use windows::core::{h, w, Interface, Result, PCWSTR};
use windows::Foundation::TimeSpan;
use windows::Win32::Foundation::{COLORREF, HANDLE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmFlush, DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE,
    DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::Sleep;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VIRTUAL_KEY, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetForegroundWindow, GetShellWindow,
    GetWindowRect, IsIconic, IsWindow, LoadCursorW, RegisterClassW, RemovePropW,
    SetForegroundWindow, SetLayeredWindowAttributes, SetPropW, SetWindowPos, ShowWindow,
    HWND_TOPMOST, IDC_ARROW, LWA_ALPHA, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
    SW_SHOW, WM_ACTIVATE, WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WNDCLASSW, WS_EX_LAYERED,
    SW_HIDE, WINDOW_EX_STYLE, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{CompositionStretch, Compositor, SpriteVisual};
use windows_numerics::{Vector2, Vector3};

use crate::apps;
use crate::draw::Painter;
use crate::flight::{self, Area};
use crate::motion;
use crate::spread;

const STAGE: PCWSTR = w!("MacOSInterfaceMissionStage");
const CLASS: PCWSTR = w!("MacOSInterfaceMissionControl");
/// Numbers left on the window for other programs to read, such as this
/// program's own tests: how many windows are set out, and where the
/// middle of the front-most and of the rear-most one is on the screen,
/// as x * 65536 + y.
const WINDOWS: PCWSTR = w!("MacOSInterface.Windows");
const FRONT_AT: PCWSTR = w!("MacOSInterface.FrontAt");
const REAR_AT: PCWSTR = w!("MacOSInterface.RearAt");
/// How long the windows take to fly apart or back, in seconds.
const LASTS: f32 = 0.30;
/// How long names take to come up, in 100 ns.
const FADE: i64 = 1_500_000;
const LABEL: f32 = 26.0;
/// The frame around the window the pointer is on.
const FRAME: f32 = 4.0;
const FRAME_ROUNDING: f32 = 10.0;
const LONGEST_TITLE: usize = 60;

/// What Mission Control is to look like, and how many times slower than
/// usual it is to move.
#[derive(Clone, Copy)]
pub struct Look {
    pub dark: bool,
    pub scale: f32,
    /// The whole screen, and the part of it the dock and the menu bar
    /// leave free, where the windows are set out.
    pub screen: RECT,
    pub room: RECT,
    /// The dock and the menu bar, which stay in front.
    pub above: [HWND; 2],
    pub slow: f32,
}

/// One window set out.
struct Shown {
    hwnd: HWND,
    /// Windows' picture of it on the stage.
    picture: isize,
    /// Where it really is, and where its picture goes.
    from: Area,
    to: Area,
}

/// What to do once Mission Control's state is no longer borrowed.
enum After {
    Nothing,
    Close,
    Choose(HWND),
    Desktop,
}

struct Mission {
    /// Holds the pictures.
    stage: HWND,
    /// Lies over the stage and takes the mouse and the keyboard.
    hwnd: HWND,
    compositor: Compositor,
    painter: Rc<Painter>,
    _target: DesktopWindowTarget,
    /// The frame around the window the pointer is on, and its name.
    frame: SpriteVisual,
    name: SpriteVisual,
    /// The name of the desktop along the top, and where it is in the
    /// window: left, top, right, bottom.
    desktop: SpriteVisual,
    desktop_at: (f32, f32, f32, f32),
    wallpaper: isize,
    /// Rear-most first, which is the order their pictures are drawn in.
    shown: Vec<Shown>,
    lit: Option<usize>,
    look: Look,
    /// The window that was in front before.
    before: HWND,
    pointer: Option<(f32, f32)>,
}

thread_local! {
    static MISSION: RefCell<Option<Mission>> = const { RefCell::new(None) };
}

fn flat(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

fn at(x: f32, y: f32) -> Vector3 {
    Vector3 { X: x, Y: y, Z: 0.0 }
}

/// Where the stage is on the screen.
fn stage_place(look: &Look) -> RECT {
    RECT { top: look.screen.top + 1, ..look.screen }
}

unsafe fn picture_at(picture: isize, place: RECT, source: Option<RECT>) {
    let mut flags = DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY;
    if source.is_some() {
        flags |= DWM_TNP_RECTSOURCE;
    }
    let properties = DWM_THUMBNAIL_PROPERTIES {
        dwFlags: flags,
        rcDestination: place,
        rcSource: source.unwrap_or_default(),
        opacity: 255,
        fVisible: true.into(),
        fSourceClientAreaOnly: false.into(),
    };
    let _ = DwmUpdateThumbnailProperties(picture, &properties);
}

impl Mission {
    /// Makes both windows and the pictures, everything still where it
    /// really is. `windows` are the windows to set out, front-most first.
    unsafe fn new(compositor: &Compositor, painter: Rc<Painter>, look: Look, windows: &[HWND]) -> Result<Mission> {
        let instance = GetModuleHandleW(None)?;
        for (name, proc) in [(STAGE, stage_proc as unsafe extern "system" fn(_, _, _, _) -> _), (CLASS, window_proc)] {
            let class = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: instance.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: name,
                ..Default::default()
            };
            RegisterClassW(&class);
        }
        // A line short of the screen, so that nothing takes it for a game
        // or a film that fills the screen and steps aside.
        let whole = stage_place(&look);
        let room = RECT { bottom: look.room.bottom.min(look.screen.bottom - 1), ..look.room };
        let (wide, tall) = (whole.right - whole.left, whole.bottom - whole.top);
        let window = |class: PCWSTR, title: PCWSTR, style: WINDOW_EX_STYLE, place: RECT| {
            CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | style,
                class,
                title,
                WS_POPUP,
                place.left,
                place.top,
                place.right - place.left,
                place.bottom - place.top,
                None,
                None,
                Some(instance.into()),
                None,
            )
        };
        // Nothing of the stage is seen but the pictures it holds.
        let ghost = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE;
        let stage = window(STAGE, w!("Mission Control Windows"), ghost, whole)?;
        let _ = SetLayeredWindowAttributes(stage, COLORREF(0), 255, LWA_ALPHA);
        let hwnd = match window(CLASS, w!("Mission Control"), Default::default(), room) {
            Ok(hwnd) => hwnd,
            Err(error) => {
                let _ = DestroyWindow(stage);
                return Err(error);
            }
        };

        // The desktop behind everything, so that the windows themselves
        // are out of sight while their pictures move.
        let desktop = GetShellWindow();
        let wallpaper = DwmRegisterThumbnail(stage, desktop).unwrap_or(0);
        if wallpaper != 0 {
            let mut all = RECT::default();
            let _ = GetWindowRect(desktop, &mut all);
            let source = RECT {
                left: whole.left - all.left,
                top: whole.top - all.top,
                right: whole.right - all.left,
                bottom: whole.bottom - all.top,
            };
            picture_at(wallpaper, RECT { left: 0, top: 0, right: wide, bottom: tall }, Some(source));
        }

        // Rear-most first: a picture is drawn over those made before it.
        let mut shown = Vec::new();
        for &window in windows.iter().rev() {
            let Some(from) = motion::frame_of(window) else { continue };
            let middle = ((from.left + from.right) / 2.0, (from.top + from.bottom) / 2.0);
            let here = middle.0 >= room.left as f32
                && middle.0 < room.right as f32
                && middle.1 >= room.top as f32
                && middle.1 < room.bottom as f32;
            if !here || IsIconic(window).as_bool() {
                continue;
            }
            let Ok(picture) = DwmRegisterThumbnail(stage, window) else { continue };
            shown.push(Shown { hwnd: window, picture, from, to: from });
        }
        let frames: Vec<Area> = shown.iter().map(|shown| shown.from).collect();
        let space = Area { left: room.left as f32, top: room.top as f32, right: room.right as f32, bottom: room.bottom as f32 };
        for (shown, to) in shown.iter_mut().zip(spread::spread(&frames, space, look.scale)) {
            shown.to = to;
        }

        let target = compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, false)?;
        let root = compositor.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(flat(1.0, 1.0))?;
        let layers = root.Children()?;
        let frame = compositor.CreateSpriteVisual()?;
        let (line, rounding) = ((FRAME * look.scale).round(), (FRAME_ROUNDING * look.scale).round());
        let outline = painter.outline(rounding, line)?;
        outline.SetStretch(CompositionStretch::Fill)?;
        let stretched = compositor.CreateNineGridBrush()?;
        stretched.SetSource(&outline)?;
        stretched.SetInsets(rounding + line)?;
        stretched.SetIsCenterHollow(true)?;
        frame.SetBrush(&stretched)?;
        frame.SetOpacity(0.0)?;
        layers.InsertAtTop(&frame)?;
        let name = compositor.CreateSpriteVisual()?;
        name.SetOpacity(0.0)?;
        layers.InsertAtTop(&name)?;
        let desktop = compositor.CreateSpriteVisual()?;
        let (words, label_wide, label_tall) = painter.label("Desktop", (LABEL * look.scale).round(), look.scale, look.dark)?;
        desktop.SetBrush(&words)?;
        desktop.SetSize(flat(label_wide, label_tall))?;
        let left = (((room.right - room.left) as f32 - label_wide) / 2.0).round();
        let top = (14.0 * look.scale).round();
        desktop.SetOffset(at(left, top))?;
        desktop.SetOpacity(0.0)?;
        layers.InsertAtTop(&desktop)?;
        target.SetRoot(&root)?;

        let mission = Mission {
            stage,
            hwnd,
            compositor: compositor.clone(),
            painter,
            _target: target,
            frame,
            name,
            desktop,
            desktop_at: (left, top, left + label_wide, top + label_tall),
            wallpaper,
            shown,
            lit: None,
            look,
            before: GetForegroundWindow(),
            pointer: None,
        };
        mission.place(0.0);
        Ok(mission)
    }

    fn tell_others(&self, name: PCWSTR, value: usize) {
        unsafe {
            let _ = SetPropW(self.hwnd, name, Some(HANDLE(value as *mut c_void)));
        }
    }

    /// Puts every picture `share` of the way from where its window is to
    /// where it is set out.
    unsafe fn place(&self, share: f32) {
        let whole = stage_place(&self.look);
        let (left, top) = (whole.left as f32, whole.top as f32);
        for shown in &self.shown {
            let now = flight::zooming(shown.from, shown.to, share);
            let place = RECT {
                left: (now.left - left).round() as i32,
                top: (now.top - top).round() as i32,
                right: (now.right - left).round() as i32,
                bottom: (now.bottom - top).round() as i32,
            };
            picture_at(shown.picture, place, None);
        }
    }

    /// Moves the pictures apart, or back together, a step for every frame
    /// of the screen.
    unsafe fn fly(&self, apart: bool) {
        let lasts = LASTS * self.look.slow;
        let began = Instant::now();
        loop {
            let time = (began.elapsed().as_secs_f32() / lasts).min(1.0);
            self.place(if apart { time } else { 1.0 - time });
            if time >= 1.0 {
                break;
            }
            if DwmFlush().is_err() {
                Sleep(8);
            }
        }
    }

    fn fade(&self, visual: &SpriteVisual, solid: f32) -> Result<()> {
        let fade = self.compositor.CreateScalarKeyFrameAnimation()?;
        fade.InsertKeyFrame(1.0, solid)?;
        fade.SetDuration(TimeSpan { Duration: FADE })?;
        visual.StartAnimation(h!("Opacity"), &fade)
    }

    /// Comes up: the windows fly apart, and the desktop's name shows.
    unsafe fn open(&self) {
        let _ = SetWindowPos(self.stage, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        for above in self.look.above {
            if !above.is_invalid() {
                let _ = SetWindowPos(above, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
        let _ = ShowWindow(self.hwnd, SW_SHOW);
        let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
        let _ = SetForegroundWindow(self.hwnd);
        self.fly(true);
        crate::dock::tried(self.fade(&self.desktop, 1.0));

        let spot = |shown: Option<&Shown>| {
            shown.map_or(0, |shown| {
                let x = (shown.to.left + shown.to.right) / 2.0;
                let y = (shown.to.top + shown.to.bottom) / 2.0;
                (x as usize) << 16 | y as usize
            })
        };
        self.tell_others(FRONT_AT, spot(self.shown.last()));
        self.tell_others(REAR_AT, spot(self.shown.first()));
        self.tell_others(WINDOWS, self.shown.len());
    }

    /// Goes away: the windows fly back to where they are, `chosen` in
    /// front of the others.
    unsafe fn close(mut self, chosen: Option<HWND>) {
        // Without a window chosen, the one that was in front is again.
        if chosen.is_none() && IsWindow(Some(self.before)).as_bool() && GetForegroundWindow() == self.hwnd {
            let _ = SetForegroundWindow(self.before);
        }
        // What it shows goes at once; the pictures fly back alone.
        let _ = ShowWindow(self.hwnd, SW_HIDE);
        if let Some(at) = chosen.and_then(|chosen| self.shown.iter().position(|shown| shown.hwnd == chosen)) {
            // Its picture is made anew, to be drawn over the others.
            let mut shown = self.shown.remove(at);
            let _ = DwmUnregisterThumbnail(shown.picture);
            shown.picture = DwmRegisterThumbnail(self.stage, shown.hwnd).unwrap_or(0);
            self.shown.push(shown);
            self.place(1.0);
            apps::bring_forward(self.shown[self.shown.len() - 1].hwnd);
        }
        // Windows that closed meanwhile have no picture to fly back.
        self.shown.retain(|shown| IsWindow(Some(shown.hwnd)).as_bool());
        self.fly(false);
        self.end();
    }

    /// Takes everything off the screen at once.
    unsafe fn end(self) {
        for name in [WINDOWS, FRONT_AT, REAR_AT] {
            let _ = RemovePropW(self.hwnd, name);
        }
        let _ = DestroyWindow(self.hwnd);
        for shown in &self.shown {
            let _ = DwmUnregisterThumbnail(shown.picture);
        }
        if self.wallpaper != 0 {
            let _ = DwmUnregisterThumbnail(self.wallpaper);
        }
        let _ = DestroyWindow(self.stage);
    }

    /// Shows which window the pointer or the keyboard is on: a frame
    /// around it and its name under it.
    unsafe fn light(&mut self, lit: Option<usize>) -> Result<()> {
        if lit == self.lit {
            return Ok(());
        }
        self.lit = lit;
        let Some(shown) = lit.and_then(|lit| self.shown.get(lit)) else {
            self.name.SetOpacity(0.0)?;
            return self.frame.SetOpacity(0.0);
        };
        let scale = self.look.scale;
        let (left, top) = (self.look.room.left as f32, self.look.room.top as f32);
        let around = (FRAME * scale).round();
        self.frame.SetOffset(at(shown.to.left - left - around, shown.to.top - top - around))?;
        self.frame.SetSize(flat(shown.to.width() + 2.0 * around, shown.to.height() + 2.0 * around))?;
        self.frame.SetOpacity(1.0)?;

        let mut title = apps::title(shown.hwnd);
        if title.chars().count() > LONGEST_TITLE {
            title = title.chars().take(LONGEST_TITLE).collect::<String>() + "…";
        }
        let (words, wide, high) = self.painter.label(&title, (LABEL * scale).round(), scale, self.look.dark)?;
        self.name.SetBrush(&words)?;
        self.name.SetSize(flat(wide, high))?;
        let middle = (shown.to.left + shown.to.right) / 2.0 - left;
        let room = (self.look.room.right - self.look.room.left) as f32;
        let x = (middle - wide / 2.0).min(room - wide - around).max(around);
        self.name.SetOffset(at(x.round(), shown.to.bottom - top + around + (8.0 * scale).round()))?;
        self.name.SetOpacity(1.0)
    }

    unsafe fn handle(&mut self, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<After> {
        let x = (lparam.0 & 0xffff) as i16 as f32;
        let y = ((lparam.0 >> 16) & 0xffff) as i16 as f32;
        let (left, top) = (self.look.room.left as f32, self.look.room.top as f32);
        let done = match message {
            // Another window was chosen some other way.
            WM_ACTIVATE => return Some(if wparam.0 & 0xffff == 0 { After::Close } else { After::Nothing }),
            WM_MOUSEMOVE => {
                let moved = self.pointer.replace((x, y)).is_some_and(|before| before != (x, y));
                let places: Vec<Area> = self.shown.iter().map(|shown| shown.to).collect();
                match moved {
                    true => self.light(spread::hit(&places, x + left, y + top)),
                    false => Ok(()),
                }
            }
            WM_LBUTTONUP => {
                let places: Vec<Area> = self.shown.iter().map(|shown| shown.to).collect();
                let (from, above, to, below) = self.desktop_at;
                return Some(match spread::hit(&places, x + left, y + top) {
                    Some(window) => After::Choose(self.shown[window].hwnd),
                    None if x >= from && x < to && y >= above && y < below => After::Desktop,
                    None => After::Close,
                });
            }
            WM_KEYDOWN => {
                let (count, lit) = (self.shown.len(), self.lit);
                // The keyboard goes through the windows from the one in
                // front, which is the last.
                let step = move |by: usize| match lit {
                    _ if count == 0 => None,
                    None => Some(count - 1),
                    Some(lit) => Some((lit + by) % count),
                };
                match VIRTUAL_KEY(wparam.0 as u16) {
                    VK_ESCAPE => return Some(After::Close),
                    VK_RETURN => return Some(After::Choose(self.shown.get(self.lit?)?.hwnd)),
                    VK_RIGHT | VK_DOWN | VK_TAB => self.light(step(count.saturating_sub(1))),
                    VK_LEFT | VK_UP => self.light(step(1)),
                    _ => return None,
                }
            }
            _ => return None,
        };
        crate::dock::tried(done);
        Some(After::Nothing)
    }
}

/// Mission Control's window, while it is open.
pub fn window() -> Option<HWND> {
    MISSION.with(|mission| mission.try_borrow().ok().and_then(|mission| mission.as_ref().map(|mission| mission.hwnd)))
}

/// Opens Mission Control with these windows, front-most first, or closes
/// it if it is open.
pub unsafe fn toggle(compositor: &Compositor, painter: Rc<Painter>, look: Look, windows: &[HWND]) {
    if let Some(mission) = take() {
        return mission.close(None);
    }
    match Mission::new(compositor, painter, look, windows) {
        Ok(mission) => {
            mission.open();
            MISSION.set(Some(mission));
        }
        Err(error) => crate::dock::tried(Err(error)),
    }
}

fn take() -> Option<Mission> {
    MISSION.with(|mission| mission.try_borrow_mut().ok().and_then(|mut mission| mission.take()))
}

/// Takes Mission Control off the screen at once.
pub unsafe fn discard() {
    if let Some(mission) = take() {
        mission.end();
    }
}

unsafe extern "system" fn stage_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    DefWindowProcW(hwnd, message, wparam, lparam)
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let after = MISSION.with(|mission| {
        mission.try_borrow_mut().ok().and_then(|mut mission| {
            mission.as_mut().filter(|mission| mission.hwnd == hwnd).and_then(|mission| mission.handle(message, wparam, lparam))
        })
    });
    match after {
        None => return DefWindowProcW(hwnd, message, wparam, lparam),
        Some(After::Nothing) => {}
        Some(After::Close) => {
            if let Some(mission) = take() {
                mission.close(None);
            }
        }
        Some(After::Choose(window)) => {
            if let Some(mission) = take() {
                mission.close(Some(window));
            }
        }
        Some(After::Desktop) => {
            if let Some(mission) = take() {
                let windows: Vec<HWND> = mission.shown.iter().map(|shown| shown.hwnd).collect();
                mission.end();
                windows.into_iter().for_each(|window| apps::minimize(window));
            }
        }
    }
    LRESULT(0)
}
