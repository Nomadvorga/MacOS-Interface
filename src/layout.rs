//! Where the dock sits and how big it is. No Windows code here, so the
//! tests run on any machine.

/// The part of the screen the dock may use, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// The dock's box on the screen, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dock {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    /// Corner radius of the glass.
    pub radius: f32,
    /// Side of one icon.
    pub icon: f32,
}

// Sizes at 100% display scale, taken from the macOS dock at its default size.
const ICON: f32 = 52.0;
const PADDING: f32 = 8.0;
const GAP: f32 = 6.0;
/// Space between the dock and the screen edge.
const LIFT: f32 = 6.0;
const SMALLEST_ICON: f32 = 16.0;
/// Corner radius as a share of the dock's height.
const ROUNDING: f32 = 0.36;

/// A dock for `icons` icons, centred along the bottom of `area`. Icons
/// shrink when the row would not fit, as they do on a Mac.
pub fn dock(area: Area, scale: f32, icons: usize) -> Dock {
    let count = icons.max(1) as f32;
    let padding = PADDING * scale;
    let gap = GAP * scale;
    let lift = LIFT * scale;

    let room = (area.right - area.left) as f32 - 2.0 * lift - 2.0 * padding - (count - 1.0) * gap;
    let icon = (ICON * scale).min(room / count).max(SMALLEST_ICON * scale).floor();

    let width = (2.0 * padding + count * icon + (count - 1.0) * gap).round() as i32;
    let height = (icon + 2.0 * padding).round() as i32;
    Dock {
        x: area.left + (area.right - area.left - width) / 2,
        y: area.bottom - lift.round() as i32 - height,
        width,
        height,
        radius: height as f32 * ROUNDING,
        icon,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Area = Area { left: 0, top: 0, right: 1920, bottom: 1032 };

    #[test]
    fn sits_centred_just_above_the_bottom() {
        let dock = dock(SCREEN, 1.0, 8);
        assert_eq!(dock.width, 8 * 52 + 7 * 6 + 16);
        assert_eq!(dock.height, 68);
        assert_eq!(dock.x, (1920 - dock.width) / 2);
        assert_eq!(dock.y + dock.height, 1032 - 6);
    }

    #[test]
    fn follows_an_area_that_does_not_start_at_zero() {
        let area = Area { left: -1280, top: 200, right: 0, bottom: 920 };
        let dock = dock(area, 1.0, 4);
        assert_eq!(dock.x + dock.width / 2, -640);
        assert_eq!(dock.y + dock.height, 914);
    }

    #[test]
    fn grows_with_the_display_scale() {
        let small = dock(SCREEN, 1.0, 5);
        let large = dock(Area { right: 3840, bottom: 2064, ..SCREEN }, 2.0, 5);
        assert_eq!(large.width, small.width * 2);
        assert_eq!(large.height, small.height * 2);
        assert_eq!(large.radius, small.radius * 2.0);
    }

    #[test]
    fn shrinks_icons_instead_of_leaving_the_screen() {
        let dock = dock(SCREEN, 1.0, 60);
        assert!(dock.icon < 52.0);
        assert!(dock.x >= SCREEN.left && dock.x + dock.width <= SCREEN.right);
        assert_eq!(dock.height, dock.icon as i32 + 16);
    }

    #[test]
    fn an_empty_dock_still_has_a_shape() {
        let dock = dock(SCREEN, 1.0, 0);
        assert_eq!(dock.width, 68);
        assert_eq!(dock.height, 68);
    }
}
