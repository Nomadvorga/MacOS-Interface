//! The paths a window's picture takes on the screen as the window opens,
//! goes into the dock, comes back out of it, or changes its size. No
//! Windows code here, so the tests run on any machine.
//!
//! Everything is in screen pixels. Time runs from 0 to 1 over a motion.

use std::f32::consts::PI;

/// A rectangle on the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Area {
    pub fn width(&self) -> f32 {
        self.right - self.left
    }

    pub fn height(&self) -> f32 {
        self.bottom - self.top
    }

    fn middle(&self) -> (f32, f32) {
        ((self.left + self.right) / 2.0, (self.top + self.bottom) / 2.0)
    }

    /// This rectangle `share` times its size around its own middle.
    fn scaled(&self, share: f32) -> Area {
        let (x, y) = self.middle();
        let (half_width, half_height) = (self.width() * share / 2.0, self.height() * share / 2.0);
        Area { left: x - half_width, top: y - half_height, right: x + half_width, bottom: y + half_height }
    }

    /// The rectangle `share` of the way from this one to `other`.
    fn towards(&self, other: &Area, share: f32) -> Area {
        let mix = |from: f32, to: f32| from + (to - from) * share;
        Area {
            left: mix(self.left, other.left),
            top: mix(self.top, other.top),
            right: mix(self.right, other.right),
            bottom: mix(self.bottom, other.bottom),
        }
    }
}

/// How long each motion takes, in seconds, measured on a Mac.
pub const OPENING: f32 = 0.26;
pub const GENIE: f32 = 0.50;
pub const SCALING: f32 = 0.34;
pub const ZOOMING: f32 = 0.30;

/// A new window starts at this share of its size.
const OPENS_FROM: f32 = 0.55;
/// A new window is see-through at first and solid from this point on.
const SOLID_AT: f32 = 0.6;
/// The share of the genie's time in which the window's lower edge reaches
/// the dock; the upper edge sets off a little before that.
const REACHING: f32 = 0.45;
const SETS_OFF: f32 = 0.32;

/// Fast at first, then settling.
fn settling(time: f32) -> f32 {
    1.0 - (1.0 - time).powi(3)
}

/// Slow at first, then ever faster.
fn gathering(time: f32) -> f32 {
    time * time
}

/// Slow at both ends.
fn gentle(time: f32) -> f32 {
    (1.0 - (time * PI).cos()) / 2.0
}

/// A window that opens grows out of its own middle and becomes solid on
/// the way. Where its picture is at `time`, and how solid from 0 to 1.
pub fn opening(window: Area, time: f32) -> (Area, f32) {
    let time = time.clamp(0.0, 1.0);
    let share = OPENS_FROM + (1.0 - OPENS_FROM) * settling(time);
    (window.scaled(share), (time / SOLID_AT).min(1.0))
}

/// A window that changes its size, as when it fills the screen and when it
/// goes back: its frame goes straight from the old place to the new one.
pub fn zooming(from: Area, to: Area, time: f32) -> Area {
    from.towards(&to, gentle(time.clamp(0.0, 1.0)))
}

/// The plain way into the dock: the whole picture shrinks towards its icon
/// and fades at the end. At 0 the window is in place, at 1 it is gone.
pub fn scaling(window: Area, icon: Area, time: f32) -> (Area, f32) {
    let time = time.clamp(0.0, 1.0);
    (window.towards(&icon, gentle(time)), ((1.0 - time) / 0.3).min(1.0))
}

/// The genie. The window's sides bend into two curves that run from its
/// upper corners down to the icon in the dock, the lower edge stretches
/// down to the icon, and then the upper edge follows it, so that the
/// picture pours down between the curves like a genie into its lamp.
///
/// At 0 the window is in place, at 1 all of it is in the icon. The dock is
/// below the window's top.
#[derive(Clone, Copy, Debug)]
pub struct Genie {
    window: Area,
    icon: Area,
    /// Where the picture's upper and lower edges are now.
    top: f32,
    bottom: f32,
    /// How far the sides have bent towards the icon, from 0 to 1.
    bent: f32,
    /// The line in the dock where everything ends up.
    floor: f32,
}

impl Genie {
    pub fn at(window: Area, icon: Area, time: f32) -> Genie {
        let time = time.clamp(0.0, 1.0);
        let floor = (icon.top + icon.bottom) / 2.0;
        let reached = gentle((time / REACHING).min(1.0));
        let poured = gathering(((time - SETS_OFF) / (1.0 - SETS_OFF)).max(0.0));
        Genie {
            window,
            icon,
            top: window.top + (floor - window.top) * poured,
            bottom: window.bottom + (floor - window.bottom) * reached,
            bent: reached,
            floor,
        }
    }

    /// Whether the genie can be done at all: it needs the icon to be
    /// below the window's upper edge.
    pub fn fits(window: Area, icon: Area) -> bool {
        (icon.top + icon.bottom) / 2.0 > window.top + 1.0
    }

    /// Where the row of the picture `share` of the way down it is on the
    /// screen.
    pub fn row(&self, share: f32) -> f32 {
        self.top + (self.bottom - self.top) * share
    }

    /// The picture's left and right edge at the screen row `y`.
    pub fn sides(&self, y: f32) -> (f32, f32) {
        let span = (self.floor - self.window.top).max(1.0);
        let down = ((y - self.window.top) / span).clamp(0.0, 1.0);
        let pull = self.bent * gentle(down);
        (
            self.window.left + (self.icon.left - self.window.left) * pull,
            self.window.right + (self.icon.right - self.window.right) * pull,
        )
    }

    /// Where the strip of the picture between two shares of its height is
    /// on the screen, in whole pixels: left, top, right, bottom. Strips
    /// that follow one another touch without a gap. `None` once the strip
    /// has been squeezed away.
    pub fn strip(&self, from: f32, to: f32) -> Option<(i32, i32, i32, i32)> {
        let top = self.row(from).round() as i32;
        let bottom = self.row(to).round() as i32;
        if bottom <= top {
            return None;
        }
        let (left, right) = self.sides((top + bottom) as f32 / 2.0);
        let left = left.round() as i32;
        Some((left, top, (right.round() as i32).max(left + 1), bottom))
    }
}

/// How many strips a picture this tall on the screen is cut into for the
/// genie. More strips make smoother sides and more work in every frame.
pub fn strips(height: f32) -> usize {
    ((height / 4.0).ceil() as usize).clamp(24, 200)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Area = Area { left: 200.0, top: 100.0, right: 1000.0, bottom: 700.0 };
    const ICON: Area = Area { left: 500.0, top: 980.0, right: 560.0, bottom: 1040.0 };

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn an_opening_window_ends_in_place_and_solid() {
        let (start, faint) = opening(WINDOW, 0.0);
        assert!(near(start.width(), WINDOW.width() * OPENS_FROM));
        assert!(near(start.middle().0, WINDOW.middle().0) && near(start.middle().1, WINDOW.middle().1));
        assert_eq!(faint, 0.0);
        let (end, solid) = opening(WINDOW, 1.0);
        assert_eq!(end, WINDOW);
        assert_eq!(solid, 1.0);
    }

    #[test]
    fn an_opening_window_only_grows() {
        let mut last = 0.0;
        for step in 0..=20 {
            let (area, _) = opening(WINDOW, step as f32 / 20.0);
            assert!(area.width() >= last);
            last = area.width();
        }
    }

    #[test]
    fn zooming_goes_from_one_frame_to_the_other() {
        let small = Area { left: 300.0, top: 200.0, right: 700.0, bottom: 500.0 };
        assert_eq!(zooming(small, WINDOW, 0.0), small);
        assert_eq!(zooming(small, WINDOW, 1.0), WINDOW);
        let half = zooming(small, WINDOW, 0.5);
        assert!(near(half.left, 250.0) && near(half.bottom, 600.0));
    }

    #[test]
    fn scaling_ends_on_the_icon_and_faded() {
        assert_eq!(scaling(WINDOW, ICON, 0.0), (WINDOW, 1.0));
        let (end, solid) = scaling(WINDOW, ICON, 1.0);
        assert_eq!(end, ICON);
        assert_eq!(solid, 0.0);
    }

    #[test]
    fn the_genie_starts_as_the_window_itself() {
        let genie = Genie::at(WINDOW, ICON, 0.0);
        assert_eq!(genie.row(0.0), WINDOW.top);
        assert_eq!(genie.row(1.0), WINDOW.bottom);
        for y in [100.0, 400.0, 700.0] {
            assert_eq!(genie.sides(y), (WINDOW.left, WINDOW.right));
        }
        assert_eq!(genie.strip(0.0, 0.5), Some((200, 100, 1000, 400)));
    }

    #[test]
    fn the_genie_ends_inside_the_icon() {
        let genie = Genie::at(WINDOW, ICON, 1.0);
        assert!(near(genie.row(0.0), 1010.0) && near(genie.row(1.0), 1010.0));
        let (left, right) = genie.sides(1010.0);
        assert!(near(left, ICON.left) && near(right, ICON.right));
        assert_eq!(genie.strip(0.0, 1.0), None);
    }

    #[test]
    fn the_lower_edge_reaches_the_dock_before_the_upper_edge_leaves() {
        let genie = Genie::at(WINDOW, ICON, SETS_OFF);
        assert_eq!(genie.row(0.0), WINDOW.top);
        assert!(genie.row(1.0) > WINDOW.bottom + 200.0);
        let genie = Genie::at(WINDOW, ICON, REACHING);
        assert!(near(genie.row(1.0), 1010.0));
        // By then the sides run all the way into the icon.
        let (left, right) = genie.sides(1010.0);
        assert!(near(left, ICON.left) && near(right, ICON.right));
        assert_eq!(genie.sides(WINDOW.top), (WINDOW.left, WINDOW.right));
    }

    #[test]
    fn the_genie_only_moves_down_and_only_narrows() {
        let mut last = (WINDOW.top, WINDOW.bottom);
        for step in 0..=50 {
            let genie = Genie::at(WINDOW, ICON, step as f32 / 50.0);
            let now = (genie.row(0.0), genie.row(1.0));
            assert!(now.0 >= last.0 && now.1 >= last.1 && now.0 <= now.1 + 0.01);
            last = now;
            let mut width = f32::MAX;
            for y in (100..=1010).step_by(10) {
                let (left, right) = genie.sides(y as f32);
                assert!(right - left <= width + 0.01 && right - left >= ICON.width() - 0.01);
                width = right - left;
            }
        }
    }

    #[test]
    fn strips_touch_and_cover_the_picture() {
        let genie = Genie::at(WINDOW, ICON, 0.4);
        let count = strips(genie.row(1.0) - genie.row(0.0));
        let mut edge = None;
        for strip in 0..count {
            let place = genie.strip(strip as f32 / count as f32, (strip + 1) as f32 / count as f32);
            let Some((left, top, right, bottom)) = place else { continue };
            assert!(right > left && bottom > top);
            if let Some(edge) = edge {
                assert_eq!(top, edge);
            }
            edge = Some(bottom);
        }
        assert_eq!(edge, Some(genie.row(1.0).round() as i32));
    }

    #[test]
    fn a_window_under_its_icon_cannot_do_the_genie() {
        assert!(Genie::fits(WINDOW, ICON));
        let above = Area { left: 500.0, top: 0.0, right: 560.0, bottom: 60.0 };
        assert!(!Genie::fits(WINDOW, above));
    }

    #[test]
    fn tall_pictures_get_more_strips_within_limits() {
        assert_eq!(strips(50.0), 24);
        assert_eq!(strips(500.0), 125);
        assert_eq!(strips(3000.0), 200);
    }
}
