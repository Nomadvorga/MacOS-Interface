//! Launchpad: every app on a pane of glass in the middle of the screen,
//! under a line that searches them by name.
//!
//! Its window exists only while it is open. Icons are fetched by a thread
//! of their own once it is on screen, those in view first, so that it
//! opens at once however many apps there are; they are kept for the next
//! time.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use windows::core::{h, w, Interface, Result, PCWSTR};
use windows::Foundation::TimeSpan;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, LoadCursorW, PostMessageW, RegisterClassW,
    RemovePropW, SetForegroundWindow, SetPropW, SetTimer, ShowWindow, IDC_ARROW, SW_SHOW, WM_ACTIVATE, WM_APP, WM_CHAR,
    WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_TIMER, WNDCLASSW,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::UI::Color;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    AnimationIterationBehavior, CompositionEasingFunction, CompositionStretch, Compositor,
    ContainerVisual, SpriteVisual,
};
use windows_numerics::{Vector2, Vector3};

use crate::apps;
use crate::board::{self, Board};
use crate::draw::{Painter, Pixels};
use crate::glass::Glass;
use crate::shade;

const CLASS: PCWSTR = w!("MacOSInterfaceLaunchpad");
/// Numbers left on the window for other programs to read, such as this
/// program's own tests: how many apps there are, how many the search
/// found, how many have their icon, and how many milliseconds it took to
/// come up.
const APPS: PCWSTR = w!("MacOSInterface.Apps");
const FOUND: PCWSTR = w!("MacOSInterface.Found");
const ICONS_KEPT: PCWSTR = w!("MacOSInterface.Icons");
const OPENED_IN: PCWSTR = w!("MacOSInterface.OpenedIn");
/// Says that icons have been fetched.
const WM_FILL: u32 = WM_APP + 1;
/// Ends the window once it has faded away.
const TIMER_GONE: usize = 1;
const GONE_AFTER: u32 = 150;
/// The window stays this far from the edges of the free screen, at 100%.
const ASIDE: f32 = 12.0;
/// The glass is never clearer than this, so that names can be read.
const FROSTED: f32 = 0.62;
const SEARCH_TEXT: f32 = 20.0;
const NAME_TEXT: f32 = 12.0;
const GLYPH: f32 = 19.0;
/// How long it takes to come up, go away and slide, in 100 ns.
const APPEAR: i64 = 1_900_000;
const LEAVE: i64 = 1_200_000;
const SLIDE: i64 = 1_600_000;
const BLINK: i64 = 11_000_000;

/// What Launchpad is to look like, and the part of the screen it may use.
#[derive(Clone, Copy)]
pub struct Look {
    pub dark: bool,
    pub scale: f32,
    pub glass: f32,
    pub free: RECT,
}

/// What to do once Launchpad's state is no longer borrowed.
enum After {
    Nothing,
    Close,
    Launch(String),
    Gone,
}

/// What Launchpad and the thread that fetches its icons tell each other.
struct Fetching {
    /// Every app, the one whose icon is wanted most first.
    wanted: Mutex<Vec<usize>>,
    /// Icons fetched and not yet taken up; none for an app without one.
    ready: Mutex<Vec<(usize, Option<Pixels>)>>,
    /// Launchpad has closed.
    over: AtomicBool,
}

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Fetches the icons of the apps that `have` none yet, the most wanted
/// first, and tells the window of each.
unsafe fn fetch(fetching: Arc<Fetching>, ids: Vec<String>, mut have: Vec<bool>, side: u32, window: isize) {
    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    while !fetching.over.load(Ordering::Relaxed) {
        let next = held(&fetching.wanted).iter().copied().find(|&app| !have[app]);
        let Some(app) = next else { break };
        have[app] = true;
        let icon = apps::icon(&ids[app], side);
        held(&fetching.ready).push((app, icon));
        let _ = PostMessageW(Some(HWND(window as *mut c_void)), WM_FILL, WPARAM(0), LPARAM(0));
    }
    CoUninitialize();
}

/// One app's place on the sheet.
struct Cell {
    holder: ContainerVisual,
    /// Its icon is in place.
    pictured: bool,
}

struct Pad {
    hwnd: HWND,
    compositor: Compositor,
    painter: Rc<Painter>,
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    /// The words in the search line: what was typed, or what to do there.
    words: SpriteVisual,
    caret: SpriteVisual,
    /// All the apps found; slides up and down behind the grid's view.
    sheet: ContainerVisual,
    /// Lights the chosen app.
    light: SpriteVisual,
    ease: CompositionEasingFunction,
    board: Board,
    look: Look,
    names: Vec<String>,
    ids: Vec<String>,
    /// Each app's place on the sheet, once it has come into view.
    cells: Vec<Option<Cell>>,
    fetching: Arc<Fetching>,
    /// The apps the search found, as they stand on the sheet.
    shown: Vec<usize>,
    /// The one Return opens, by its place on the sheet.
    chosen: Option<usize>,
    /// How far the sheet has slid up.
    slid: f32,
    query: String,
    /// Where the pointer last was, to tell its moves from the grid moving
    /// under it.
    pointer: Option<(f32, f32)>,
    /// Fading away.
    leaving: bool,
}

thread_local! {
    static PAD: RefCell<Option<Pad>> = const { RefCell::new(None) };
    /// The icons fetched so far, by what the shell opens for each app, and
    /// the size they were fetched at.
    static ICONS: RefCell<(u32, HashMap<String, Rc<Pixels>>)> = RefCell::new((0, HashMap::new()));
}

fn flat(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

fn at(x: f32, y: f32) -> Vector3 {
    Vector3 { X: x, Y: y, Z: 0.0 }
}

fn span(length: i64) -> TimeSpan {
    TimeSpan { Duration: length }
}

impl Pad {
    unsafe fn new(compositor: &Compositor, painter: Rc<Painter>, look: Look, list: Vec<(String, String)>) -> Result<Pad> {
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassW(&class);

        let scale = look.scale;
        let aside = (ASIDE * scale).round();
        let room = ((look.free.right - look.free.left) as f32, (look.free.bottom - look.free.top) as f32);
        let board = board::board(scale, (room.0 - 2.0 * aside, room.1 - 2.0 * aside));
        // A little above the middle, where the eye looks first.
        let left = look.free.left + ((room.0 - board.width) / 2.0).round() as i32;
        let top = look.free.top + ((room.1 - board.height) * 0.42).round() as i32;
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            CLASS,
            w!("Launchpad"),
            WS_POPUP,
            left,
            top,
            board.width as i32,
            board.height as i32,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        crate::dock::show_what_is_behind(hwnd);

        let target = compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, false)?;
        let root = compositor.CreateContainerVisual()?;
        root.SetSize(flat(board.width, board.height))?;
        root.SetCenterPoint(at(board.width / 2.0, board.height / 2.0))?;
        root.SetOpacity(0.0)?;
        let layers = root.Children()?;

        // The glass, with its shadow around it.
        let (wide, high) = (board.width - 2.0 * board.margin, board.height - 2.0 * board.margin);
        let shadow = compositor.CreateSpriteVisual()?;
        shadow.SetRelativeSizeAdjustment(flat(1.0, 1.0))?;
        let around = shade::shadow(board.radius, board.margin);
        let picture = painter.icon(&around, around.width as f32)?;
        picture.SetStretch(CompositionStretch::Fill)?;
        let stretched = compositor.CreateNineGridBrush()?;
        stretched.SetSource(&picture)?;
        stretched.SetInsets((board.radius + board.margin).ceil())?;
        shadow.SetBrush(&stretched)?;
        layers.InsertAtTop(&shadow)?;
        let glass = Glass::new(compositor)?;
        let pane = glass.visual();
        pane.SetOffset(at(board.margin, board.margin))?;
        pane.SetSize(flat(wide, high))?;
        glass.outline().SetSize(flat(wide, high))?;
        glass.shape(&painter, board.radius, scale, look.dark)?;
        glass.look(look.dark, FROSTED + (1.0 - FROSTED) * look.glass.clamp(0.0, 1.0))?;
        layers.InsertAtTop(pane)?;

        // The search line.
        let shade = if look.dark { 1.0 } else { 0.0 };
        let tone = (shade * 255.0) as u8;
        let side = (GLYPH * scale).round();
        let glyph = compositor.CreateSpriteVisual()?;
        glyph.SetSize(flat(side, side))?;
        glyph.SetOffset(at(board.margin + (22.0 * scale).round(), board.margin + ((board.search - side) / 2.0).round()))?;
        glyph.SetBrush(&painter.magnifier(side, shade)?)?;
        glyph.SetOpacity(0.6)?;
        layers.InsertAtTop(&glyph)?;
        let words = compositor.CreateSpriteVisual()?;
        layers.InsertAtTop(&words)?;
        let caret = compositor.CreateSpriteVisual()?;
        caret.SetSize(flat((2.0 * scale).round(), (24.0 * scale).round()))?;
        caret.SetBrush(&compositor.CreateColorBrushWithColor(Color { A: 255, R: 10, G: 132, B: 255 })?)?;
        let blink = compositor.CreateScalarKeyFrameAnimation()?;
        for (when, solid) in [(0.0, 1.0), (0.5, 1.0), (0.58, 0.0), (0.92, 0.0), (1.0, 1.0)] {
            blink.InsertKeyFrame(when, solid)?;
        }
        blink.SetDuration(span(BLINK))?;
        blink.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
        caret.StartAnimation(h!("Opacity"), &blink)?;
        layers.InsertAtTop(&caret)?;
        let line = compositor.CreateSpriteVisual()?;
        line.SetSize(flat(wide - 2.0 * board.edge, scale.round().max(1.0)))?;
        line.SetOffset(at(board.margin + board.edge, board.margin + board.search - scale.round().max(1.0)))?;
        line.SetBrush(&compositor.CreateColorBrushWithColor(Color { A: 36, R: tone, G: tone, B: tone })?)?;
        layers.InsertAtTop(&line)?;

        // The grid: a sheet of apps behind a view that cuts it off.
        let view = compositor.CreateContainerVisual()?;
        view.SetOffset(at(board.view.0, board.view.1))?;
        view.SetSize(flat(board.view.2, board.view.3))?;
        view.SetClip(&compositor.CreateInsetClip()?)?;
        let sheet = compositor.CreateContainerVisual()?;
        let light = compositor.CreateSpriteVisual()?;
        let inset = (3.0 * scale).round();
        let lit = flat(board.cell.0 - 2.0 * inset, board.cell.1 - 2.0 * inset);
        light.SetSize(lit)?;
        light.SetBrush(&compositor.CreateColorBrushWithColor(Color { A: 38, R: tone, G: tone, B: tone })?)?;
        let rounding = compositor.CreateRoundedRectangleGeometry()?;
        rounding.SetSize(lit)?;
        rounding.SetCornerRadius(flat((16.0 * scale).round(), (16.0 * scale).round()))?;
        light.SetClip(&compositor.CreateGeometricClipWithGeometry(&rounding)?)?;
        light.SetOpacity(0.0)?;
        sheet.Children()?.InsertAtTop(&light)?;
        view.Children()?.InsertAtTop(&sheet)?;
        layers.InsertAtTop(&view)?;
        target.SetRoot(&root)?;

        let ease = compositor.CreateCubicBezierEasingFunction(flat(0.2, 0.0), flat(0.0, 1.0))?.cast()?;
        let (names, ids): (Vec<String>, Vec<String>) = list.into_iter().unzip();
        // Icons kept from last time, as far as they still serve.
        let side = board.icon as u32;
        let have: Vec<bool> = ICONS.with_borrow_mut(|(kept_at, kept)| {
            if *kept_at != side {
                kept.clear();
                *kept_at = side;
            }
            kept.retain(|id, _| ids.contains(id));
            ids.iter().map(|id| kept.contains_key(id)).collect()
        });
        let fetching = Arc::new(Fetching {
            wanted: Mutex::new((0..ids.len()).collect()),
            ready: Mutex::new(Vec::new()),
            over: AtomicBool::new(false),
        });
        if have.contains(&false) {
            let (fetching, ids, window) = (fetching.clone(), ids.clone(), hwnd.0 as isize);
            std::thread::spawn(move || fetch(fetching, ids, have, side, window));
        }
        let mut pad = Pad {
            hwnd,
            compositor: compositor.clone(),
            painter,
            _target: target,
            root,
            words,
            caret,
            sheet,
            light,
            ease,
            board,
            look,
            cells: names.iter().map(|_| None).collect(),
            fetching,
            shown: (0..names.len()).collect(),
            names,
            ids,
            chosen: None,
            slid: 0.0,
            query: String::new(),
            pointer: None,
            leaving: false,
        };
        pad.write()?;
        pad.view()?;
        pad.tell_others(APPS, pad.names.len());
        pad.tell_others(FOUND, pad.names.len());
        pad.tell_others(ICONS_KEPT, ICONS.with_borrow(|(_, kept)| kept.len()));
        Ok(pad)
    }

    fn tell_others(&self, name: PCWSTR, value: usize) {
        unsafe {
            let _ = SetPropW(self.hwnd, name, Some(HANDLE(value as *mut c_void)));
        }
    }

    fn shade(&self) -> f32 {
        if self.look.dark { 1.0 } else { 0.0 }
    }

    /// Comes up: grows a little and becomes solid.
    fn appear(&self) -> Result<()> {
        let fade = self.compositor.CreateScalarKeyFrameAnimation()?;
        fade.InsertKeyFrameWithEasingFunction(1.0, 1.0, &self.ease)?;
        fade.SetDuration(span(APPEAR))?;
        self.root.StartAnimation(h!("Opacity"), &fade)?;
        let grow = self.compositor.CreateVector3KeyFrameAnimation()?;
        grow.InsertKeyFrame(0.0, Vector3 { X: 0.93, Y: 0.93, Z: 1.0 })?;
        grow.InsertKeyFrameWithEasingFunction(1.0, Vector3 { X: 1.0, Y: 1.0, Z: 1.0 }, &self.ease)?;
        grow.SetDuration(span(APPEAR))?;
        self.root.StartAnimation(h!("Scale"), &grow)
    }

    /// Starts fading away. Returns whether it was not already doing so.
    fn leave(&mut self) -> bool {
        if self.leaving {
            return false;
        }
        self.leaving = true;
        let faded = (|| {
            let fade = self.compositor.CreateScalarKeyFrameAnimation()?;
            fade.InsertKeyFrameWithEasingFunction(1.0, 0.0, &self.ease)?;
            fade.SetDuration(span(LEAVE))?;
            self.root.StartAnimation(h!("Opacity"), &fade)?;
            let shrink = self.compositor.CreateVector3KeyFrameAnimation()?;
            shrink.InsertKeyFrameWithEasingFunction(1.0, Vector3 { X: 0.96, Y: 0.96, Z: 1.0 }, &self.ease)?;
            shrink.SetDuration(span(LEAVE))?;
            self.root.StartAnimation(h!("Scale"), &shrink)
        })();
        crate::dock::tried(faded);
        true
    }

    /// Shows what was typed in the search line, with the caret after it.
    unsafe fn write(&mut self) -> Result<()> {
        let board = &self.board;
        let scale = self.look.scale;
        let left = board.margin + ((22.0 + GLYPH + 12.0) * scale).round();
        let room = board.width - board.margin - board.edge - left;
        let (text, solid) = match self.query.is_empty() {
            true => ("Search", 0.45),
            false => (self.query.as_str(), 1.0),
        };
        let (picture, wide, high) = self.painter.fitted(text, SEARCH_TEXT * scale, room, self.shade())?;
        self.words.SetBrush(&picture)?;
        self.words.SetSize(flat(wide, high))?;
        self.words.SetOffset(at(left, board.margin + ((board.search - high) / 2.0).round()))?;
        self.words.SetOpacity(solid)?;
        let after = if self.query.is_empty() { 0.0 } else { wide + scale.round() };
        let tall = (24.0 * scale).round();
        self.caret.SetOffset(at(left + after, board.margin + ((board.search - tall) / 2.0).round()))
    }

    /// Takes up a changed search: finds the apps, puts them in their
    /// places from the top, and chooses the best one.
    unsafe fn sift(&mut self) -> Result<()> {
        self.shown = board::find(&self.names, &self.query);
        self.chosen = (!self.query.trim().is_empty() && !self.shown.is_empty()).then_some(0);
        self.slid = 0.0;
        let _ = self.sheet.StopAnimation(h!("Offset"));
        self.sheet.SetOffset(at(0.0, 0.0))?;
        for cell in self.cells.iter().flatten() {
            cell.holder.SetIsVisible(false)?;
        }
        for (spot, &app) in self.shown.iter().enumerate() {
            if let Some(cell) = &self.cells[app] {
                let (x, y) = self.board.place(spot);
                cell.holder.SetOffset(at(x, y))?;
                cell.holder.SetIsVisible(true)?;
            }
        }
        self.aim()?;
        self.tell_others(FOUND, self.shown.len());
        self.view()
    }

    /// The places on the sheet that are in view, or nearly.
    fn in_view(&self) -> std::ops::Range<usize> {
        let first = (self.slid / self.board.cell.1) as usize * self.board.columns;
        let last = first + (self.board.rows + 1) * self.board.columns;
        first.min(self.shown.len())..last.min(self.shown.len())
    }

    /// Makes sure every app in view has its place on the sheet, and asks
    /// for their icons before all others.
    unsafe fn view(&mut self) -> Result<()> {
        let range = self.in_view();
        for spot in range.clone() {
            let app = self.shown[spot];
            if self.cells[app].is_none() {
                let cell = self.cell(app)?;
                let (x, y) = self.board.place(spot);
                cell.holder.SetOffset(at(x, y))?;
                self.sheet.Children()?.InsertAtTop(&cell.holder)?;
                self.cells[app] = Some(cell);
            }
        }
        // Then the apps further down, then those above, then the rest.
        let mut wanted: Vec<usize> = self.shown[range.start..].to_vec();
        wanted.extend(&self.shown[..range.start]);
        let mut found = vec![false; self.names.len()];
        for &app in &self.shown {
            found[app] = true;
        }
        wanted.extend((0..self.names.len()).filter(|&app| !found[app]));
        *held(&self.fetching.wanted) = wanted;
        Ok(())
    }

    /// Takes up the icons that have been fetched.
    unsafe fn fill(&mut self) -> Result<()> {
        let ready = std::mem::take(&mut *held(&self.fetching.ready));
        for (app, icon) in ready {
            let Some(icon) = icon else { continue };
            let icon = Rc::new(icon);
            ICONS.with_borrow_mut(|(_, kept)| kept.insert(self.ids[app].clone(), icon.clone()));
            if let Some(cell) = self.cells[app].as_mut().filter(|cell| !cell.pictured) {
                cell.pictured = true;
                let holder = cell.holder.clone();
                self.picture(&holder, &icon)?;
            }
        }
        self.tell_others(ICONS_KEPT, ICONS.with_borrow(|(_, kept)| kept.len()));
        Ok(())
    }

    /// Puts an app's icon in its place.
    unsafe fn picture(&self, holder: &ContainerVisual, pixels: &Pixels) -> Result<()> {
        let board = &self.board;
        let icon = self.compositor.CreateSpriteVisual()?;
        icon.SetSize(flat(board.icon, board.icon))?;
        icon.SetOffset(at(((board.cell.0 - board.icon) / 2.0).round(), board.icon_top))?;
        icon.SetBrush(&self.painter.icon(pixels, board.icon)?)?;
        holder.Children()?.InsertAtTop(&icon)
    }

    /// Puts the light on the chosen app.
    fn aim(&self) -> Result<()> {
        let Some(spot) = self.chosen else { return self.light.SetOpacity(0.0) };
        let (x, y) = self.board.place(spot);
        let inset = (3.0 * self.look.scale).round();
        self.light.SetOffset(at(x + inset, y + inset))?;
        self.light.SetOpacity(1.0)
    }

    /// Slides the sheet so that it is `to` further up than at rest.
    unsafe fn slide(&mut self, to: f32) -> Result<()> {
        let to = to.clamp(0.0, self.board.furthest(self.shown.len()));
        if to == self.slid {
            return Ok(());
        }
        self.slid = to;
        let glide = self.compositor.CreateVector3KeyFrameAnimation()?;
        glide.InsertKeyFrameWithEasingFunction(1.0, at(0.0, -to), &self.ease)?;
        glide.SetDuration(span(SLIDE))?;
        self.sheet.StartAnimation(h!("Offset"), &glide)?;
        self.view()
    }

    /// Chooses the app `by` places further on, and brings it into view.
    unsafe fn step(&mut self, by: isize) -> Result<()> {
        let count = self.shown.len() as isize;
        if count == 0 {
            return Ok(());
        }
        let next = match self.chosen {
            None => 0,
            Some(spot) => {
                let next = spot as isize + by;
                // Off the end of a column there is nowhere to go, except
                // down to a last row that is not full.
                match next {
                    next if (0..count).contains(&next) => next,
                    next if next >= count && by > 1 && spot as isize / by < (count - 1) / by => count - 1,
                    _ => spot as isize,
                }
            }
        } as usize;
        self.chosen = Some(next);
        self.aim()?;
        self.slide(self.board.reveal(next, self.slid))
    }

    /// One app's place on the sheet: its icon, if it has been fetched,
    /// over its name.
    unsafe fn cell(&self, app: usize) -> Result<Cell> {
        let board = &self.board;
        let compositor = &self.compositor;
        let holder = compositor.CreateContainerVisual()?;
        holder.SetSize(flat(board.cell.0, board.cell.1))?;
        let room = board.cell.0 - (8.0 * self.look.scale).round();
        let (picture, wide, high) =
            self.painter.fitted(&self.names[app], NAME_TEXT * self.look.scale, room, self.shade())?;
        let name = compositor.CreateSpriteVisual()?;
        name.SetBrush(&picture)?;
        name.SetSize(flat(wide, high))?;
        name.SetOffset(at(
            ((board.cell.0 - wide) / 2.0).round(),
            board.name_top + ((board.name_height - high) / 2.0).round(),
        ))?;
        holder.Children()?.InsertAtTop(&name)?;
        let kept = ICONS.with_borrow(|(_, kept)| kept.get(&self.ids[app]).cloned());
        if let Some(pixels) = &kept {
            self.picture(&holder, pixels)?;
        }
        Ok(Cell { holder, pictured: kept.is_some() })
    }

    unsafe fn handle(&mut self, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<After> {
        let x = (lparam.0 & 0xffff) as i16 as f32;
        let y = ((lparam.0 >> 16) & 0xffff) as i16 as f32;
        if message == WM_TIMER && wparam.0 == TIMER_GONE {
            return Some(After::Gone);
        }
        if message == WM_ACTIVATE {
            // Another window was chosen: Launchpad is no longer wanted.
            return Some(if wparam.0 & 0xffff == 0 { After::Close } else { After::Nothing });
        }
        if self.leaving {
            return None;
        }
        let done = match message {
            WM_FILL => self.fill(),
            WM_MOUSEMOVE => {
                let moved = self.pointer.replace((x, y)).is_some_and(|before| before != (x, y));
                let spot = self.board.hit(x, y, self.slid, self.shown.len());
                if moved && spot.is_some() && spot != self.chosen {
                    self.chosen = spot;
                    self.aim()
                } else {
                    Ok(())
                }
            }
            WM_LBUTTONUP => {
                let spot = self.board.hit(x, y, self.slid, self.shown.len())?;
                return Some(After::Launch(self.ids[self.shown[spot]].clone()));
            }
            WM_MOUSEWHEEL => {
                let notches = ((wparam.0 >> 16) & 0xffff) as i16 as f32 / 120.0;
                self.slide(self.slid - notches * self.board.cell.1)
            }
            WM_KEYDOWN => {
                let columns = self.board.columns as isize;
                let page = self.board.rows as f32 * self.board.cell.1;
                match windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY(wparam.0 as u16) {
                    VK_ESCAPE if self.query.is_empty() => return Some(After::Close),
                    VK_ESCAPE => {
                        self.query.clear();
                        self.write().and_then(|()| self.sift())
                    }
                    VK_RETURN => {
                        let spot = self.chosen?;
                        return Some(After::Launch(self.ids[*self.shown.get(spot)?].clone()));
                    }
                    VK_LEFT => self.step(-1),
                    VK_RIGHT => self.step(1),
                    VK_UP => self.step(-columns),
                    VK_DOWN => self.step(columns),
                    VK_PRIOR => self.slide(self.slid - page),
                    VK_NEXT => self.slide(self.slid + page),
                    VK_HOME => self.slide(0.0),
                    VK_END => self.slide(f32::MAX),
                    _ => return None,
                }
            }
            WM_CHAR => {
                match char::from_u32(wparam.0 as u32) {
                    Some('\u{8}') => {
                        self.query.pop();
                    }
                    Some(letter) if !letter.is_control() => self.query.push(letter),
                    _ => return Some(After::Nothing),
                }
                self.write().and_then(|()| self.sift())
            }
            _ => return None,
        };
        crate::dock::tried(done);
        Some(After::Nothing)
    }
}

/// Runs `work` on Launchpad if it is open and not in use further up the
/// call stack.
fn with_pad<T>(work: impl FnOnce(&mut Pad) -> T) -> Option<T> {
    PAD.with(|pad| pad.try_borrow_mut().ok().and_then(|mut pad| pad.as_mut().map(work)))
}

/// Opens Launchpad, or closes it if it is open.
pub unsafe fn toggle(compositor: &Compositor, painter: Rc<Painter>, look: Look) {
    if with_pad(|pad| !pad.leaving) == Some(true) {
        return close();
    }
    // One that is still fading away makes room at once.
    discard();
    let started = Instant::now();
    let pad = match Pad::new(compositor, painter, look, apps::installed()) {
        Ok(pad) => pad,
        Err(error) => return crate::dock::tried(Err(error)),
    };
    let hwnd = pad.hwnd;
    PAD.set(Some(pad));
    let _ = ShowWindow(hwnd, SW_SHOW);
    let _ = SetForegroundWindow(hwnd);
    with_pad(|pad| {
        crate::dock::tried(pad.appear());
        pad.tell_others(OPENED_IN, started.elapsed().as_millis() as usize);
    });
}

/// Launchpad's window, while it is open.
pub fn window() -> Option<HWND> {
    PAD.with(|pad| pad.try_borrow().ok().and_then(|pad| pad.as_ref().map(|pad| pad.hwnd)))
}

/// Lets Launchpad fade away, if it is open.
pub unsafe fn close() {
    if let Some((hwnd, true)) = with_pad(|pad| (pad.hwnd, pad.leave())) {
        SetTimer(Some(hwnd), TIMER_GONE, GONE_AFTER, None);
    }
}

/// Takes Launchpad off the screen at once.
pub unsafe fn discard() {
    let pad = PAD.with(|pad| pad.try_borrow_mut().ok().and_then(|mut pad| pad.take()));
    if let Some(pad) = pad {
        pad.fetching.over.store(true, Ordering::Relaxed);
        for name in [APPS, FOUND, ICONS_KEPT, OPENED_IN] {
            let _ = RemovePropW(pad.hwnd, name);
        }
        let _ = DestroyWindow(pad.hwnd);
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let after = with_pad(|pad| match pad.hwnd == hwnd {
        true => pad.handle(message, wparam, lparam),
        false => None,
    });
    match after.flatten() {
        None => return DefWindowProcW(hwnd, message, wparam, lparam),
        Some(After::Nothing) => {}
        Some(After::Close) => close(),
        Some(After::Launch(id)) => {
            close();
            apps::start(&id);
        }
        Some(After::Gone) => discard(),
    }
    LRESULT(0)
}
