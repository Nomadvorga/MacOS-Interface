//! The menu bar along the top of the screen, as on a Mac: the Windows mark,
//! the name of the app in front, and on the right the notification area's
//! icons, the keyboard's language, the Control Centre, a bell for the
//! notifications and the clock.
//!
//! Like the dock it is a window of the compositor's pictures. It is painted
//! when the app in front, the icons or the minute change, and not between.

use std::cell::Cell;
use std::ffi::c_void;
use std::rc::Rc;

use windows::core::{w, Interface, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, RECT, SYSTEMTIME, WPARAM};
use windows::Win32::Globalization::{GetDateFormatEx, GetTimeFormatEx, TIME_NOSECONDS};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::Shell::{ABN_FULLSCREENAPP, ABN_POSCHANGED};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, LoadCursorW, RegisterClassW, RemovePropW, SetPropW, SetTimer,
    SetWindowPos, ShowWindow, HWND_TOPMOST, IDC_ARROW, MA_NOACTIVATE, SWP_NOACTIVATE, SW_HIDE,
    SW_SHOWNOACTIVATE, WM_APP, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_RBUTTONUP, WM_TIMECHANGE,
    WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{Compositor, ContainerVisual, SpriteVisual};
use windows_numerics::{Vector2, Vector3};

use crate::draw::Painter;
use crate::glass::Glass;
use crate::taskbar;
use crate::tray::Shown;

const CLASS: PCWSTR = w!("MacOSInterfaceMenuBar");
/// Windows' notices to the menu bar as a bar at the screen edge.
const WM_BAR: u32 = WM_APP + 1;
const TIMER_MINUTE: usize = 1;
/// Left on the window for other programs: how far from the left the
/// keyboard's language is shown, and its two letters as two numbers.
const LANGUAGE_AT: PCWSTR = w!("MacOSInterface.LanguageAt");
const LANGUAGE_IS: PCWSTR = w!("MacOSInterface.Language");
/// How many menus the bar shows; the middle of each is left under
/// `MacOSInterface.Menu0` and so on.
const MENUS: PCWSTR = w!("MacOSInterface.Menus");
const MOST_MENUS: usize = 16;

// Sizes at 100% display scale.
const HEIGHT: f32 = 30.0;
const EDGE: f32 = 16.0;
const GAP: f32 = 14.0;
const MARK: f32 = 14.0;
const TEXT: f32 = 13.0;
const ICON: f32 = 16.0;
const SWITCHES: f32 = 15.0;
const LANGUAGE: f32 = 16.0;
/// Sent when the pointer leaves the window, once asked for.
const WM_MOUSELEAVE: u32 = 0x02A3;

/// How tinted the bar is for a setting of the glass: never so clear that
/// its words are lost against a wallpaper of their own colour.
fn frosted(glass: f32) -> f32 {
    0.7 + 0.3 * glass.clamp(0.0, 1.0)
}

/// A part of the bar that can be clicked.
#[derive(Clone, Copy, PartialEq)]
pub enum Spot {
    Mark,
    App,
    /// One of the menus after the app's name, counted from the left.
    Menu(usize),
    Icon(u64),
    Language,
    Switches,
    Bell,
    Clock,
}

pub enum Event {
    /// A click at this many pixels from the left; `true` for the right
    /// button.
    Click(f32, bool),
    /// The minute changed, or the clock was set.
    Minute,
    /// The pointer came onto the bar.
    Pointer,
    /// Another bar at the screen edge came or went.
    Moved,
}

pub struct Bar {
    pub hwnd: HWND,
    compositor: Compositor,
    painter: Rc<Painter>,
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    glass: Glass,
    mark: SpriteVisual,
    app: SpriteVisual,
    language: SpriteVisual,
    switches: SpriteVisual,
    bell: SpriteVisual,
    clock: SpriteVisual,
    icons: Vec<(u64, SpriteVisual)>,
    /// The menus of the app in front, after its name.
    menus: Vec<(String, SpriteVisual)>,
    /// What can be clicked: from where to where.
    spots: Vec<(Spot, f32, f32)>,
    name: String,
    /// The keyboard's language, as shown.
    letters: String,
    dark: bool,
    scale: f32,
    width: f32,
    /// The strip of screen kept free for the bar.
    kept: Option<RECT>,
}

thread_local! {
    static TELL: Cell<Option<fn(Event)>> = const { Cell::new(None) };
    /// The pointer is on the bar.
    static INSIDE: Cell<bool> = const { Cell::new(false) };
}

fn flat(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

/// The date and time as the menu bar shows them, in the user's language.
unsafe fn now() -> String {
    let mut date = [0u16; 80];
    let mut time = [0u16; 80];
    let date_length = GetDateFormatEx(PCWSTR::null(), Default::default(), None, w!("ddd d MMM"), Some(&mut date), None);
    let time_length = GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, None, PCWSTR::null(), Some(&mut time));
    // Both lengths count the closing zero.
    let text = |units: &[u16], length: i32| String::from_utf16_lossy(&units[..(length.max(1) - 1) as usize]);
    format!("{}  {}", text(&date, date_length), text(&time, time_length))
}

impl Bar {
    /// Makes the bar; `fit` puts it on the screen. `tell` hears of clicks.
    pub unsafe fn new(compositor: &Compositor, painter: Rc<Painter>, tell: fn(Event)) -> Result<Bar> {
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
            w!("Menu Bar"),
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
        crate::dock::show_what_is_behind(hwnd);
        TELL.set(Some(tell));

        let target = compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, false)?;
        let root = compositor.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(flat(1.0, 1.0))?;
        // A flat pane: square corners and no light on its edge.
        let glass = Glass::new(compositor)?;
        glass.visual().SetRelativeSizeAdjustment(flat(1.0, 1.0))?;
        root.Children()?.InsertAtTop(glass.visual())?;
        let sprite = || -> Result<SpriteVisual> {
            let sprite = compositor.CreateSpriteVisual()?;
            root.Children()?.InsertAtTop(&sprite)?;
            Ok(sprite)
        };
        let (mark, app, switches, clock) = (sprite()?, sprite()?, sprite()?, sprite()?);
        let (language, bell) = (sprite()?, sprite()?);
        target.SetRoot(&root)?;
        taskbar::join(hwnd, WM_BAR);

        Ok(Bar {
            hwnd,
            compositor: compositor.clone(),
            painter,
            _target: target,
            root,
            glass,
            mark,
            app,
            language,
            switches,
            bell,
            clock,
            icons: Vec::new(),
            menus: Vec::new(),
            spots: Vec::new(),
            name: String::new(),
            letters: String::new(),
            dark: false,
            scale: 1.0,
            width: 0.0,
            kept: None,
        })
    }

    fn height(&self) -> f32 {
        (HEIGHT * self.scale).round()
    }

    pub fn window(&self) -> HWND {
        self.hwnd
    }

    /// Where the bar is on the screen, for programs that ask where the
    /// notification area is.
    pub fn place(&self) -> Option<RECT> {
        self.kept
    }

    /// Puts the bar along the top of `screen` in this look, keeps other
    /// windows off it, and paints everything anew.
    pub unsafe fn fit(&mut self, screen: RECT, scale: f32, dark: bool, glass: f32) -> Result<()> {
        self.scale = scale;
        self.dark = dark;
        self.width = (screen.right - screen.left) as f32;
        let tall = self.height() as i32;
        let strip = taskbar::offer(self.hwnd, RECT { bottom: screen.top + tall, ..screen }, true);
        if self.kept != Some(strip) {
            self.kept = Some(strip);
            taskbar::keep(self.hwnd, strip, true);
        }
        let _ = SetWindowPos(
            self.hwnd,
            Some(HWND_TOPMOST),
            strip.left,
            strip.top,
            strip.right - strip.left,
            tall,
            SWP_NOACTIVATE,
        );
        let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);

        self.glass.look(dark, frosted(glass))?;
        self.glass.outline().SetSize(flat(self.width, tall as f32))?;
        self.paint()
    }

    /// Changes only how clear the glass is.
    pub fn tint(&self, glass: f32) -> Result<()> {
        self.glass.look(self.dark, frosted(glass))
    }

    fn shade(&self) -> f32 {
        if self.dark { 1.0 } else { 0.0 }
    }

    /// Paints the parts that do not come from elsewhere, and the clock.
    unsafe fn paint(&mut self) -> Result<()> {
        let mark = (MARK * self.scale).round();
        self.mark.SetBrush(&self.painter.mark(mark, self.shade())?)?;
        self.mark.SetSize(flat(mark, mark))?;
        let switches = (SWITCHES * self.scale).round();
        self.switches.SetBrush(&self.painter.switches(switches, self.shade())?)?;
        self.switches.SetSize(flat(switches, switches))?;
        self.bell.SetBrush(&self.painter.bell(switches, self.shade())?)?;
        self.bell.SetSize(flat(switches, switches))?;
        let letters = std::mem::take(&mut self.letters);
        self.frame(&letters)?;
        self.letters = letters;
        let name = std::mem::take(&mut self.name);
        self.words(false, &name)?;
        self.name = name;
        let titles: Vec<String> = self.menus.iter().map(|(title, _)| title.clone()).collect();
        self.write_menus(&titles)?;
        self.tick()
    }

    unsafe fn words(&self, clock: bool, text: &str) -> Result<()> {
        let sprite = if clock { &self.clock } else { &self.app };
        if text.is_empty() {
            return sprite.SetSize(flat(0.0, 0.0));
        }
        let (picture, width, height) = self.painter.words(text, TEXT * self.scale, !clock, self.shade())?;
        sprite.SetBrush(&picture)?;
        sprite.SetSize(flat(width, height))
    }

    /// Shows the name of the app in front.
    pub unsafe fn app(&mut self, name: &str) -> Result<()> {
        if name == self.name {
            return Ok(());
        }
        self.name = name.to_string();
        self.words(false, name)?;
        self.arrange()
    }

    /// Shows the menus of the app in front after its name.
    pub unsafe fn menus(&mut self, titles: &[String]) -> Result<()> {
        if self.menus.iter().map(|(title, _)| title).eq(titles) {
            return Ok(());
        }
        self.write_menus(titles)?;
        self.arrange()
    }

    unsafe fn write_menus(&mut self, titles: &[String]) -> Result<()> {
        for (_, sprite) in self.menus.drain(..) {
            self.root.Children()?.Remove(&sprite)?;
        }
        for title in titles {
            let sprite = self.compositor.CreateSpriteVisual()?;
            let (picture, width, height) = self.painter.words(title, TEXT * self.scale, false, self.shade())?;
            sprite.SetBrush(&picture)?;
            sprite.SetSize(flat(width, height))?;
            self.root.Children()?.InsertAtTop(&sprite)?;
            self.menus.push((title.clone(), sprite));
        }
        Ok(())
    }

    /// Where a menu's name starts on the screen, for its menu to hang
    /// from.
    pub fn menu_at(&self, index: usize) -> Option<i32> {
        let (_, from, _) = self.spots.iter().find(|(spot, _, _)| *spot == Spot::Menu(index))?;
        Some(self.kept?.left + *from as i32)
    }

    unsafe fn frame(&self, letters: &str) -> Result<()> {
        if letters.is_empty() {
            return self.language.SetSize(flat(0.0, 0.0));
        }
        let (picture, width, height) = self.painter.framed(letters, (LANGUAGE * self.scale).round(), self.shade())?;
        self.language.SetBrush(&picture)?;
        self.language.SetSize(flat(width, height))
    }

    /// Shows which language the keyboard types in.
    pub unsafe fn language(&mut self, letters: &str) -> Result<()> {
        if letters == self.letters {
            return Ok(());
        }
        self.letters = letters.to_string();
        let packed = letters.encode_utf16().take(2).fold(0, |packed, unit| packed << 16 | unit as isize);
        self.tell_others(LANGUAGE_IS, packed);
        self.frame(letters)?;
        self.arrange()
    }

    /// Shows the time, and asks to be woken when the minute is over.
    pub unsafe fn tick(&mut self) -> Result<()> {
        self.words(true, &now())?;
        let time: SYSTEMTIME = GetLocalTime();
        let left = 60_000 - (time.wSecond as u32 * 1000 + time.wMilliseconds as u32);
        SetTimer(Some(self.hwnd), TIMER_MINUTE, left + 50, None);
        self.arrange()
    }

    /// Shows these notification-area icons.
    pub unsafe fn icons(&mut self, shown: &[Shown]) -> Result<()> {
        for (_, sprite) in self.icons.drain(..) {
            self.root.Children()?.Remove(&sprite)?;
        }
        let side = (ICON * self.scale).round();
        for icon in shown {
            let sprite = self.compositor.CreateSpriteVisual()?;
            sprite.SetBrush(&self.painter.icon(&icon.picture, side)?)?;
            sprite.SetSize(flat(side, side))?;
            self.root.Children()?.InsertAtTop(&sprite)?;
            self.icons.push((icon.key, sprite));
        }
        self.arrange()
    }

    /// Takes up a new painter after the graphics card lost its pictures.
    /// The icons must be given again.
    pub unsafe fn repaint(&mut self, painter: Rc<Painter>) -> Result<()> {
        self.painter = painter;
        self.paint()
    }

    /// Lines everything up: mark and app name from the left, clock,
    /// switches and icons from the right.
    fn arrange(&mut self) -> Result<()> {
        let scale = self.scale;
        let tall = self.height();
        let (edge, gap) = ((EDGE * scale).round(), (GAP * scale).round());
        let half = gap / 2.0;
        self.spots.clear();
        let put = |sprite: &SpriteVisual, left: f32| -> Result<f32> {
            let size = sprite.Size()?;
            sprite.SetOffset(Vector3 { X: left.round(), Y: ((tall - size.Y) / 2.0).round(), Z: 0.0 })?;
            Ok(size.X)
        };

        let mut x = edge;
        for (spot, sprite) in [(Spot::Mark, &self.mark), (Spot::App, &self.app)] {
            let wide = put(sprite, x)?;
            self.spots.push((spot, x - half, x + wide + half));
            x += wide + gap;
        }

        let menus_from = x;
        let mut right = self.width - edge;
        let fixed = [
            (Spot::Clock, &self.clock),
            (Spot::Bell, &self.bell),
            (Spot::Switches, &self.switches),
            (Spot::Language, &self.language),
        ];
        let icons = self.icons.iter().rev().map(|(key, sprite)| (Spot::Icon(*key), sprite));
        for (spot, sprite) in fixed.into_iter().chain(icons) {
            let wide = sprite.Size()?.X;
            if wide == 0.0 {
                continue;
            }
            right -= wide;
            put(sprite, right)?;
            self.spots.push((spot, right - half, right + wide + half));
            if spot == Spot::Language {
                self.tell_others(LANGUAGE_AT, (right + wide / 2.0) as isize);
            }
            right -= gap;
        }

        // The menus take the room that is left; those that do not fit are
        // left out.
        let space = (gap * 0.7).round();
        let mut x = menus_from - half + space;
        let mut shown = 0;
        for (index, (_, sprite)) in self.menus.iter().enumerate() {
            let wide = sprite.Size()?.X;
            let fits = x + wide + space <= right;
            sprite.SetIsVisible(fits)?;
            if fits {
                put(sprite, x)?;
                self.spots.push((Spot::Menu(index), x - space, x + wide + space));
                if index < MOST_MENUS {
                    let name = HSTRING::from(format!("MacOSInterface.Menu{index}"));
                    self.tell_others(PCWSTR(name.as_ptr()), (x + wide / 2.0) as isize);
                }
                shown += 1;
            }
            x += wide + 2.0 * space;
        }
        self.tell_others(MENUS, shown);
        Ok(())
    }

    /// Leaves a number on the window for other programs to read, such as
    /// screen readers' scripts and this program's own tests.
    fn tell_others(&self, name: PCWSTR, value: isize) {
        unsafe {
            let _ = SetPropW(self.hwnd, name, Some(HANDLE(value as *mut c_void)));
        }
    }

    /// What is at this many pixels from the left.
    pub fn spot(&self, x: f32) -> Option<Spot> {
        self.spots.iter().find(|(_, from, to)| x >= *from && x < *to).map(|(spot, _, _)| *spot)
    }

    pub unsafe fn close(self) {
        taskbar::leave(self.hwnd);
        for name in [LANGUAGE_AT, LANGUAGE_IS, MENUS] {
            let _ = RemovePropW(self.hwnd, name);
        }
        for index in 0..MOST_MENUS {
            let name = HSTRING::from(format!("MacOSInterface.Menu{index}"));
            let _ = RemovePropW(self.hwnd, PCWSTR(name.as_ptr()));
        }
        let _ = DestroyWindow(self.hwnd);
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let event = match message {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONUP | WM_RBUTTONUP => {
            Event::Click((lparam.0 & 0xffff) as i16 as f32, message == WM_RBUTTONUP)
        }
        WM_TIMER | WM_TIMECHANGE => Event::Minute,
        WM_MOUSEMOVE => {
            if INSIDE.replace(true) {
                return LRESULT(0);
            }
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut track);
            Event::Pointer
        }
        WM_MOUSELEAVE => {
            INSIDE.set(false);
            return LRESULT(0);
        }
        WM_BAR => match wparam.0 as u32 {
            // A game or film has taken the whole screen: step aside.
            ABN_FULLSCREENAPP => {
                let _ = ShowWindow(hwnd, if lparam.0 == 0 { SW_SHOWNOACTIVATE } else { SW_HIDE });
                return LRESULT(0);
            }
            ABN_POSCHANGED => Event::Moved,
            _ => return LRESULT(0),
        },
        _ => return DefWindowProcW(hwnd, message, wparam, lparam),
    };
    if let Some(tell) = TELL.get() {
        tell(event);
    }
    LRESULT(0)
}
