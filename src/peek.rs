//! Previews of an app's windows in a row above its icon, to pick one from.
//!
//! The row is a pane of glass in a window of its own. The little pictures
//! of the windows are Windows' own live thumbnails: its compositor draws
//! them and keeps them up to date, and this program only says where.

use std::cell::Cell;
use std::rc::Rc;

use windows::core::{w, Interface, Result, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY,
    DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, LoadCursorW, RegisterClassW, SetWindowPos,
    ShowWindow, HWND_TOPMOST, IDC_ARROW, MA_NOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE,
    SW_SHOWNOACTIVATE, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WNDCLASSW, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::UI::Color;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionRoundedRectangleGeometry, CompositionStretch, Compositor, ContainerVisual, SpriteVisual,
};
use windows_numerics::{Vector2, Vector3};

use crate::apps;
use crate::draw::Painter;
use crate::glass::Glass;
use crate::layout::{self, Previews};
use crate::shade;

const CLASS: PCWSTR = w!("BeautifulTaskbarPreviews");
/// Sent when the pointer leaves the window, once asked for.
const WM_MOUSELEAVE: u32 = 0x02A3;
/// The row stays this far from the sides of the screen, at 100% scale.
const ASIDE: f32 = 8.0;
const TEXT: f32 = 12.0;
/// The glass under the previews is never clearer than this, so that the
/// titles can be read on any wallpaper.
const FROSTED: f32 = 0.6;

pub enum Event {
    /// The pointer is at this place in the row's window.
    Pointer(f32, f32),
    Left,
    Click(f32, f32),
}

/// What a click in the row asks for.
pub enum Hit {
    Show(HWND),
    Close(HWND),
}

pub struct Peek {
    hwnd: HWND,
    compositor: Compositor,
    painter: Rc<Painter>,
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    glass: Glass,
    shadow: SpriteVisual,
    /// Lights the card under the pointer.
    light: SpriteVisual,
    light_shape: CompositionRoundedRectangleGeometry,
    button: SpriteVisual,
    titles: Vec<SpriteVisual>,
    /// The windows shown, in the row's order, each with its thumbnail.
    windows: Vec<(HWND, isize)>,
    plan: Option<Previews>,
    lit: Option<usize>,
}

thread_local! {
    static TELL: Cell<Option<fn(Event)>> = const { Cell::new(None) };
    /// The pointer is on the row.
    static INSIDE: Cell<bool> = const { Cell::new(false) };
}

fn flat(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

fn at(x: f32, y: f32) -> Vector3 {
    Vector3 { X: x, Y: y, Z: 0.0 }
}

impl Peek {
    /// Makes the row's window; `show` puts windows in it. `tell` hears of
    /// the pointer.
    pub unsafe fn new(compositor: &Compositor, painter: Rc<Painter>, tell: fn(Event)) -> Result<Peek> {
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
            w!("Window Previews"),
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
        let shadow = compositor.CreateSpriteVisual()?;
        shadow.SetRelativeSizeAdjustment(flat(1.0, 1.0))?;
        let glass = Glass::new(compositor)?;
        let light = compositor.CreateSpriteVisual()?;
        let light_shape = compositor.CreateRoundedRectangleGeometry()?;
        light.SetClip(&compositor.CreateGeometricClipWithGeometry(&light_shape)?)?;
        light.SetOpacity(0.0)?;
        let button = compositor.CreateSpriteVisual()?;
        button.SetOpacity(0.0)?;
        let layers = root.Children()?;
        layers.InsertAtTop(&shadow)?;
        layers.InsertAtTop(glass.visual())?;
        layers.InsertAtTop(&light)?;
        layers.InsertAtTop(&button)?;
        target.SetRoot(&root)?;

        Ok(Peek {
            hwnd,
            compositor: compositor.clone(),
            painter,
            _target: target,
            root,
            glass,
            shadow,
            light,
            light_shape,
            button,
            titles: Vec::new(),
            windows: Vec::new(),
            plan: None,
            lit: None,
        })
    }

    /// The windows in the row, in its order; none while it is put away.
    pub fn windows(&self) -> Vec<HWND> {
        self.windows.iter().map(|(window, _)| *window).collect()
    }

    unsafe fn forget(&mut self) {
        for (_, thumbnail) in self.windows.drain(..) {
            if thumbnail != 0 {
                let _ = DwmUnregisterThumbnail(thumbnail);
            }
        }
    }

    /// Shows these windows in a row centred on `middle` and standing on
    /// `bottom`, both on the screen, without leaving `screen`.
    pub unsafe fn show(
        &mut self,
        windows: &[HWND],
        middle: i32,
        bottom: i32,
        screen: RECT,
        scale: f32,
        dark: bool,
        glass: f32,
    ) -> Result<()> {
        self.forget();
        let mut sizes = Vec::with_capacity(windows.len());
        for &window in windows {
            let thumbnail = DwmRegisterThumbnail(self.hwnd, window).unwrap_or(0);
            let size = match thumbnail {
                0 => SIZE::default(),
                thumbnail => DwmQueryThumbnailSourceSize(thumbnail).unwrap_or_default(),
            };
            // A window that cannot be pictured still gets a card.
            sizes.push(if size.cx > 0 && size.cy > 0 { (size.cx as f32, size.cy as f32) } else { (16.0, 10.0) });
            self.windows.push((window, thumbnail));
        }
        let aside = (ASIDE * scale).round();
        let room = (screen.right - screen.left) as f32 - 2.0 * aside;
        let plan = layout::previews(&sizes, scale, room);
        for (_, thumbnail) in self.windows.drain(plan.cards.len()..) {
            if thumbnail != 0 {
                let _ = DwmUnregisterThumbnail(thumbnail);
            }
        }

        // The glass, with its shadow around it.
        let (wide, high) = (plan.width - 2.0 * plan.margin, plan.height - 2.0 * plan.margin);
        let pane = self.glass.visual();
        pane.SetOffset(at(plan.margin, plan.margin))?;
        pane.SetSize(flat(wide, high))?;
        self.glass.outline().SetSize(flat(wide, high))?;
        self.glass.shape(&self.painter, plan.radius, scale, dark)?;
        self.glass.look(dark, FROSTED + (1.0 - FROSTED) * glass.clamp(0.0, 1.0))?;
        let around = shade::shadow(plan.radius, plan.margin);
        let picture = self.painter.icon(&around, around.width as f32)?;
        picture.SetStretch(CompositionStretch::Fill)?;
        let stretched = self.compositor.CreateNineGridBrush()?;
        stretched.SetSource(&picture)?;
        stretched.SetInsets((plan.radius + plan.margin).ceil())?;
        self.shadow.SetBrush(&stretched)?;

        // What lights a card, and its close button.
        let shade = if dark { 1.0 } else { 0.0 };
        let tone = (shade * 255.0) as u8;
        self.light.SetBrush(&self.compositor.CreateColorBrushWithColor(Color { A: 34, R: tone, G: tone, B: tone })?)?;
        let rounding = plan.radius - plan.inset;
        self.light_shape.SetCornerRadius(flat(rounding, rounding))?;
        self.light.SetOpacity(0.0)?;
        self.button.SetBrush(&self.painter.cross(plan.button, shade)?)?;
        self.button.SetSize(flat(plan.button, plan.button))?;
        self.button.SetOpacity(0.0)?;
        self.lit = None;

        for title in self.titles.drain(..) {
            self.root.Children()?.Remove(&title)?;
        }
        for (card, (window, thumbnail)) in plan.cards.iter().zip(&self.windows) {
            let room = card.width - 2.0 * plan.inset - plan.button - plan.inset / 2.0;
            let (words, wide, high) = self.painter.fitted(&apps::title(*window), TEXT * scale, room, shade)?;
            let title = self.compositor.CreateSpriteVisual()?;
            title.SetBrush(&words)?;
            title.SetSize(flat(wide, high))?;
            title.SetOffset(at(card.left + plan.inset, plan.title_top + ((plan.title_height - high) / 2.0).round()))?;
            self.root.Children()?.InsertAtTop(&title)?;
            self.titles.push(title);

            if *thumbnail != 0 {
                let (left, top, wide, high) = card.picture;
                let place = DWM_THUMBNAIL_PROPERTIES {
                    dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY,
                    rcDestination: RECT {
                        left: left as i32,
                        top: top as i32,
                        right: (left + wide) as i32,
                        bottom: (top + high) as i32,
                    },
                    opacity: 255,
                    fVisible: true.into(),
                    fSourceClientAreaOnly: false.into(),
                    ..Default::default()
                };
                let _ = DwmUpdateThumbnailProperties(*thumbnail, &place);
            }
        }

        let left = (middle as f32 - plan.width / 2.0)
            .min(screen.right as f32 - aside + plan.margin - plan.width)
            .max(screen.left as f32 + aside - plan.margin);
        let _ = SetWindowPos(
            self.hwnd,
            Some(HWND_TOPMOST),
            left.round() as i32,
            bottom + plan.margin as i32 - plan.height as i32,
            plan.width as i32,
            plan.height as i32,
            SWP_NOACTIVATE,
        );
        let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        self.plan = Some(plan);
        Ok(())
    }

    /// Keeps the row in front of the dock, whose window reaches up behind
    /// the row's lower edge.
    pub unsafe fn raise(&self) {
        let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }

    /// Puts the row away.
    pub unsafe fn hide(&mut self) {
        let _ = ShowWindow(self.hwnd, SW_HIDE);
        self.forget();
        self.plan = None;
        self.lit = None;
        INSIDE.set(false);
    }

    /// Lights the card under the pointer, which is at this place in the
    /// row's window, or nowhere on it.
    pub fn pointer(&mut self, place: Option<(f32, f32)>) -> Result<()> {
        let Some(plan) = &self.plan else { return Ok(()) };
        let lit = place.and_then(|(x, y)| plan.hit(x, y));
        if lit == self.lit {
            return Ok(());
        }
        self.lit = lit;
        let Some(card) = lit.and_then(|lit| plan.cards.get(lit)) else {
            self.button.SetOpacity(0.0)?;
            return self.light.SetOpacity(0.0);
        };
        self.light.SetOffset(at(card.left, plan.top))?;
        self.light.SetSize(flat(card.width, plan.tall))?;
        self.light_shape.SetSize(flat(card.width, plan.tall))?;
        self.light.SetOpacity(1.0)?;
        let (left, top) = plan.button_at(card);
        self.button.SetOffset(at(left, top))?;
        self.button.SetOpacity(1.0)
    }

    /// What a click at this place in the row's window is on.
    pub fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        let plan = self.plan.as_ref()?;
        let index = plan.hit(x, y)?;
        let (window, _) = *self.windows.get(index)?;
        Some(match plan.on_button(&plan.cards[index], x, y) {
            true => Hit::Close(window),
            false => Hit::Show(window),
        })
    }

    /// Takes up a new painter after the graphics card lost its pictures.
    pub fn repaint(&mut self, painter: Rc<Painter>) {
        self.painter = painter;
    }

    pub unsafe fn close(mut self) {
        self.forget();
        let _ = DestroyWindow(self.hwnd);
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let x = (lparam.0 & 0xffff) as i16 as f32;
    let y = ((lparam.0 >> 16) & 0xffff) as i16 as f32;
    let event = match message {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            if !INSIDE.replace(true) {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut track);
            }
            Event::Pointer(x, y)
        }
        WM_MOUSELEAVE => {
            INSIDE.set(false);
            Event::Left
        }
        WM_LBUTTONUP => Event::Click(x, y),
        _ => return DefWindowProcW(hwnd, message, wparam, lparam),
    };
    if let Some(tell) = TELL.get() {
        tell(event);
    }
    LRESULT(0)
}
