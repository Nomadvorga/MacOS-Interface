//! The settings window, laid out like the Dock pane of macOS's System
//! Settings: grouped rows with sliders and switches, each taking effect as
//! it is moved.
//!
//! It is drawn here rather than built from Windows' controls, which cannot
//! be made to look the part. It exists only while it is open.

use std::cell::RefCell;
use std::ffi::c_void;

use windows::core::{w, Result, BOOL, PCWSTR};
use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F, D2D_SIZE_U};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_TRAILING,
};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, InvalidateRect, MonitorFromPoint, ValidateRect, MONITORINFO,
    MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, LoadCursorW, RegisterClassW,
    SetForegroundWindow, ShowWindow, IDC_ARROW, SW_SHOWNORMAL, WINDOW_EX_STYLE, WM_DESTROY,
    WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WNDCLASSW, WS_CAPTION,
    WS_OVERLAPPED, WS_SYSMENU,
};
use windows_numerics::Vector2;

/// The switches, by their place in `Values::switches`.
pub const HIDING: usize = 0;
pub const BOUNCE: usize = 1;
pub const DOTS: usize = 2;
pub const BAR: usize = 3;
pub const TRAY: usize = 4;
pub const REPLACE: usize = 5;
pub const AUTOSTART: usize = 6;
pub const PREVIEWS: usize = 7;
pub const MOTION: usize = 8;
pub const GENIE: usize = 9;

/// The sliders, by their place in `Values::sliders`.
pub const SIZE: usize = 0;
pub const MAGNIFY: usize = 1;
pub const GLASS: usize = 2;

#[derive(Clone, Copy)]
pub struct Values {
    /// Each from 0 to 1.
    pub sliders: [f32; 3],
    pub switches: [bool; 10],
}

pub enum Change {
    Slider(usize, f32),
    Switch(usize, bool),
    /// A slider was taken hold of, or let go.
    Holding(bool),
    Closed,
}

enum Row {
    Slider(&'static str, &'static str, &'static str, usize),
    Switch(&'static str, usize),
}

const GROUPS: [&[Row]; 4] = [
    &[
        Row::Slider("Size", "Small", "Large", SIZE),
        Row::Slider("Magnification", "Off", "Large", MAGNIFY),
        Row::Slider("Liquid Glass", "Clear", "Tinted", GLASS),
    ],
    &[
        Row::Switch("Automatically hide and show the Dock", HIDING),
        Row::Switch("Animate opening applications", BOUNCE),
        Row::Switch("Show indicators for open applications", DOTS),
        Row::Switch("Show window previews when pointing at an application", PREVIEWS),
        Row::Switch("Animate windows opening, minimizing and zooming", MOTION),
        Row::Switch("Minimize windows using the genie effect", GENIE),
    ],
    &[
        Row::Switch("Show the menu bar", BAR),
        Row::Switch("Show notification-area icons in the menu bar", TRAY),
    ],
    &[
        Row::Switch("Hide the Windows taskbar", REPLACE),
        Row::Switch("Start with Windows", AUTOSTART),
    ],
];

// Sizes at 100% display scale.
const WIDTH: f32 = 500.0;
const MARGIN: f32 = 20.0;
const GROUP_GAP: f32 = 16.0;
const SLIDER_ROW: f32 = 58.0;
const SWITCH_ROW: f32 = 42.0;
const INSET: f32 = 16.0;
const CORNER: f32 = 10.0;
/// Where a slider's track starts, from the left of its group.
const TRACK_FROM: f32 = 170.0;
const TRACK_DOWN: f32 = 23.0;
const KNOB: f32 = 9.0;
const SWITCH_WIDE: f32 = 38.0;
const SWITCH_TALL: f32 = 22.0;

const CLASS: PCWSTR = w!("MacOSInterfaceSettings");

struct Colours {
    back: D2D1_COLOR_F,
    group: D2D1_COLOR_F,
    line: D2D1_COLOR_F,
    text: D2D1_COLOR_F,
    faint: D2D1_COLOR_F,
    track: D2D1_COLOR_F,
}

const fn grey(shade: f32, alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: shade, g: shade, b: shade, a: alpha }
}

const LIGHT: Colours = Colours {
    back: grey(0.925, 1.0),
    group: grey(1.0, 1.0),
    line: grey(0.0, 0.10),
    text: grey(0.0, 0.86),
    faint: grey(0.0, 0.50),
    track: grey(0.0, 0.13),
};
const DARK: Colours = Colours {
    back: grey(0.118, 1.0),
    group: grey(0.175, 1.0),
    line: grey(1.0, 0.10),
    text: grey(1.0, 0.90),
    faint: grey(1.0, 0.50),
    track: grey(1.0, 0.17),
};
const BLUE: D2D1_COLOR_F = D2D1_COLOR_F { r: 0.04, g: 0.52, b: 1.0, a: 1.0 };
const GREEN: D2D1_COLOR_F = D2D1_COLOR_F { r: 0.20, g: 0.78, b: 0.35, a: 1.0 };

struct Prefs {
    hwnd: HWND,
    values: Values,
    dark: bool,
    scale: f32,
    tell: fn(Change),
    /// The slider being dragged.
    held: Option<usize>,
    factory: ID2D1Factory,
    target: Option<ID2D1HwndRenderTarget>,
    text: IDWriteTextFormat,
    small: IDWriteTextFormat,
    small_right: IDWriteTextFormat,
}

thread_local! {
    static PREFS: RefCell<Option<Prefs>> = const { RefCell::new(None) };
}

/// Where a row is and what it is: left, top, right, bottom in units of
/// 100% display scale.
fn rows() -> Vec<(&'static Row, [f32; 4], bool)> {
    let mut rows = Vec::new();
    let mut top = MARGIN;
    for group in GROUPS {
        for (index, row) in group.iter().enumerate() {
            let tall = match row {
                Row::Slider(..) => SLIDER_ROW,
                Row::Switch(..) => SWITCH_ROW,
            };
            rows.push((row, [MARGIN, top, WIDTH - MARGIN, top + tall], index == 0));
            top += tall;
        }
        top += GROUP_GAP;
    }
    rows
}

fn height() -> f32 {
    rows().last().map_or(0.0, |(_, place, _)| place[3]) + MARGIN
}

/// The ends of a slider's track and its height, for a row at `place`.
fn track(place: &[f32; 4]) -> (f32, f32, f32) {
    (place[0] + TRACK_FROM, place[2] - INSET - KNOB, place[1] + TRACK_DOWN)
}

/// Opens the settings window, or brings it forward if it is open. `tell` is
/// called with every change the user makes.
pub unsafe fn open(values: Values, dark: bool, scale: f32, tell: fn(Change)) -> Result<()> {
    let open = PREFS.with_borrow(|prefs| prefs.as_ref().map(|prefs| prefs.hwnd));
    if let Some(hwnd) = open {
        let _ = SetForegroundWindow(hwnd);
        return Ok(());
    }

    let instance = GetModuleHandleW(None)?;
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: instance.into(),
        hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
        lpszClassName: CLASS,
        ..Default::default()
    };
    RegisterClassW(&class);

    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
    let mut frame = RECT { left: 0, top: 0, right: (WIDTH * scale) as i32, bottom: (height() * scale) as i32 };
    let _ = AdjustWindowRectExForDpi(&mut frame, style, false, WINDOW_EX_STYLE(0), (96.0 * scale) as u32);
    let (wide, tall) = (frame.right - frame.left, frame.bottom - frame.top);
    let monitor = MonitorFromPoint(Default::default(), MONITOR_DEFAULTTOPRIMARY);
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = GetMonitorInfoW(monitor, &mut info);
    let free = info.rcWork;
    let hwnd = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        CLASS,
        w!("Dock Settings"),
        style,
        free.left + (free.right - free.left - wide) / 2,
        (free.top + (free.bottom - free.top - tall) / 2).max(free.top),
        wide,
        tall,
        None,
        None,
        Some(instance.into()),
        None,
    )?;
    let on = BOOL::from(dark);
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
        &raw const on as *const c_void,
        size_of::<BOOL>() as u32,
    );

    let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
    let format = |size: f32| -> Result<IDWriteTextFormat> {
        let format = write.CreateTextFormat(
            w!("Segoe UI Variable Text"),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size * scale,
            w!(""),
        )?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        Ok(format)
    };
    let small_right = format(11.0)?;
    small_right.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
    let prefs = Prefs {
        hwnd,
        values,
        dark,
        scale,
        tell,
        held: None,
        factory: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
        target: None,
        text: format(13.0)?,
        small: format(11.0)?,
        small_right,
    };
    PREFS.set(Some(prefs));
    let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
    let _ = SetForegroundWindow(hwnd);
    Ok(())
}

/// Shows these values in the window, if it is open: something else changed
/// them.
pub unsafe fn show(values: Values) {
    PREFS.with(|prefs| {
        if let Ok(mut prefs) = prefs.try_borrow_mut() {
            if let Some(prefs) = prefs.as_mut() {
                prefs.values = values;
                let _ = InvalidateRect(Some(prefs.hwnd), None, false);
            }
        }
    });
}

pub unsafe fn close() {
    let open = PREFS.with_borrow(|prefs| prefs.as_ref().map(|prefs| prefs.hwnd));
    if let Some(hwnd) = open {
        let _ = DestroyWindow(hwnd);
    }
}

impl Prefs {
    unsafe fn paint(&mut self) -> Result<()> {
        let target = match &self.target {
            Some(target) => target.clone(),
            None => {
                let size = D2D_SIZE_U {
                    width: (WIDTH * self.scale) as u32,
                    height: (height() * self.scale) as u32,
                };
                // 96 makes Direct2D's units equal to pixels.
                let properties = D2D1_RENDER_TARGET_PROPERTIES { dpiX: 96.0, dpiY: 96.0, ..Default::default() };
                let window = D2D1_HWND_RENDER_TARGET_PROPERTIES { hwnd: self.hwnd, pixelSize: size, ..Default::default() };
                let target = self.factory.CreateHwndRenderTarget(&properties, &window)?;
                self.target = Some(target.clone());
                target
            }
        };
        let colours = if self.dark { &DARK } else { &LIGHT };
        let scale = self.scale;
        let ink = |colour: &D2D1_COLOR_F| -> Result<ID2D1SolidColorBrush> {
            target.CreateSolidColorBrush(colour, None)
        };
        let (group, line, text, faint, rail) =
            (ink(&colours.group)?, ink(&colours.line)?, ink(&colours.text)?, ink(&colours.faint)?, ink(&colours.track)?);
        let (blue, green, white, rim) = (ink(&BLUE)?, ink(&GREEN)?, ink(&grey(1.0, 1.0))?, ink(&grey(0.0, 0.22))?);
        let pill = |left: f32, top: f32, right: f32, bottom: f32, radius: f32| D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F { left: left * scale, top: top * scale, right: right * scale, bottom: bottom * scale },
            radiusX: radius * scale,
            radiusY: radius * scale,
        };
        let knob = |x: f32, y: f32| {
            let shape = D2D1_ELLIPSE { point: Vector2 { X: x * scale, Y: y * scale }, radiusX: KNOB * scale, radiusY: KNOB * scale };
            target.FillEllipse(&shape, &white);
            target.DrawEllipse(&shape, &rim, scale, None);
        };
        let write = |words: &str, format: &IDWriteTextFormat, place: [f32; 4], brush: &ID2D1SolidColorBrush| {
            let words: Vec<u16> = words.encode_utf16().collect();
            let place = D2D_RECT_F { left: place[0] * scale, top: place[1] * scale, right: place[2] * scale, bottom: place[3] * scale };
            target.DrawText(&words, format, &place, brush, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
        };

        target.BeginDraw();
        target.Clear(Some(&colours.back));
        let rows = rows();
        // One rounded box behind each group of rows.
        let mut start = 0;
        for (index, (_, place, _)) in rows.iter().enumerate() {
            let last = rows.get(index + 1).is_none_or(|(_, _, first)| *first);
            if last {
                let top = rows[start].1[1];
                target.FillRoundedRectangle(&pill(place[0], top, place[2], place[3], CORNER), &group);
                start = index + 1;
            }
        }

        for (row, place, first) in &rows {
            if !first {
                let y = place[1] * scale;
                target.DrawLine(
                    Vector2 { X: (place[0] + INSET) * scale, Y: y },
                    Vector2 { X: place[2] * scale, Y: y },
                    &line,
                    scale,
                    None,
                );
            }
            match row {
                Row::Slider(title, low, high, which) => {
                    let (from, to, y) = track(place);
                    let value = self.values.sliders[*which].clamp(0.0, 1.0);
                    let at = from + value * (to - from);
                    write(title, &self.text, [place[0] + INSET, y - 14.0, from - 8.0, y + 14.0], &text);
                    target.FillRoundedRectangle(&pill(from - KNOB, y - 2.0, to + KNOB, y + 2.0, 2.0), &rail);
                    target.FillRoundedRectangle(&pill(from - KNOB, y - 2.0, at, y + 2.0, 2.0), &blue);
                    knob(at, y);
                    write(low, &self.small, [from - KNOB, y + 10.0, at.max(from) + 80.0, y + 30.0], &faint);
                    write(high, &self.small_right, [to - 80.0, y + 10.0, to + KNOB, y + 30.0], &faint);
                }
                Row::Switch(title, which) => {
                    let on = self.values.switches[*which];
                    let right = place[2] - INSET;
                    let middle = (place[1] + place[3]) / 2.0;
                    write(title, &self.text, [place[0] + INSET, place[1], right - SWITCH_WIDE - 8.0, place[3]], &text);
                    let half = SWITCH_TALL / 2.0;
                    let body = pill(right - SWITCH_WIDE, middle - half, right, middle + half, half);
                    target.FillRoundedRectangle(&body, if on { &green } else { &rail });
                    knob(if on { right - half } else { right - SWITCH_WIDE + half }, middle);
                }
            }
        }
        match target.EndDraw(None, None) {
            // The graphics card was reset; start over at the next paint.
            Err(error) if error.code() == D2DERR_RECREATE_TARGET => {
                self.target = None;
                let _ = InvalidateRect(Some(self.hwnd), None, false);
                Ok(())
            }
            done => done,
        }
    }

    /// Moves the held slider to the pointer.
    unsafe fn slide(&mut self, x: f32) {
        let Some(which) = self.held else { return };
        let found = rows().into_iter().find(|(row, _, _)| matches!(row, Row::Slider(_, _, _, slider) if *slider == which));
        let Some((_, place, _)) = found else { return };
        let (from, to, _) = track(&place);
        let value = ((x - from) / (to - from)).clamp(0.0, 1.0);
        if value != self.values.sliders[which] {
            self.values.sliders[which] = value;
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }
}

/// What a mouse message leads to, worked out while the window's state is
/// borrowed and told to the dock afterwards.
unsafe fn mouse(message: u32, x: f32, y: f32) -> Vec<Change> {
    PREFS.with_borrow_mut(|prefs| {
        let Some(prefs) = prefs else { return Vec::new() };
        let (x, y) = (x / prefs.scale, y / prefs.scale);
        let mut changes = Vec::new();
        match message {
            WM_LBUTTONDOWN => {
                let under = rows().into_iter().find(|(_, place, _)| y >= place[1] && y < place[3]);
                match under {
                    Some((Row::Slider(_, _, _, which), place, _)) => {
                        let (from, to, _) = track(&place);
                        if x >= from - 2.0 * KNOB && x <= to + 2.0 * KNOB {
                            prefs.held = Some(*which);
                            SetCapture(prefs.hwnd);
                            prefs.slide(x);
                            changes.push(Change::Holding(true));
                            changes.push(Change::Slider(*which, prefs.values.sliders[*which]));
                        }
                    }
                    Some((Row::Switch(_, which), place, _)) => {
                        if x >= place[2] - INSET - SWITCH_WIDE - 8.0 && x < place[2] {
                            let on = !prefs.values.switches[*which];
                            prefs.values.switches[*which] = on;
                            let _ = InvalidateRect(Some(prefs.hwnd), None, false);
                            changes.push(Change::Switch(*which, on));
                        }
                    }
                    None => {}
                }
            }
            WM_MOUSEMOVE => {
                if let Some(which) = prefs.held {
                    let before = prefs.values.sliders[which];
                    prefs.slide(x);
                    if prefs.values.sliders[which] != before {
                        changes.push(Change::Slider(which, prefs.values.sliders[which]));
                    }
                }
            }
            WM_LBUTTONUP => {
                if prefs.held.take().is_some() {
                    let _ = ReleaseCapture();
                    changes.push(Change::Holding(false));
                }
            }
            _ => {}
        }
        changes
    })
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_PAINT => {
            PREFS.with_borrow_mut(|prefs| {
                if let Some(prefs) = prefs {
                    let _ = prefs.paint();
                }
            });
            let _ = ValidateRect(Some(hwnd), None);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP => {
            let x = (lparam.0 & 0xffff) as i16 as f32;
            let y = ((lparam.0 >> 16) & 0xffff) as i16 as f32;
            let tell = PREFS.with_borrow(|prefs| prefs.as_ref().map(|prefs| prefs.tell));
            for change in mouse(message, x, y) {
                if let Some(tell) = tell {
                    tell(change);
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            if let Some(prefs) = PREFS.take() {
                (prefs.tell)(Change::Closed);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}
