//! Where everything in the dock sits, and how the row swells around the
//! pointer. No Windows code here, so the tests run on any machine.
//!
//! All positions are in pixels inside the dock's window, which is as wide as
//! the screen and stands on its bottom edge.

use std::f32::consts::FRAC_PI_2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Icon,
    /// The thin line between the apps and the bin.
    Divider,
}

/// A stretch of the row: where it starts and how wide it is at rest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    pub left: f32,
    pub width: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    /// Side of an icon at 100% display scale.
    pub icon: f32,
    /// How many times larger the icon under the pointer gets; 1 is off.
    pub magnify: f32,
    /// Display scale: 1.5 on a screen set to 150%.
    pub scale: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub width: f32,
    pub height: f32,
    /// Side of an icon at rest.
    pub icon: f32,
    pub gap: f32,
    /// The glass at rest.
    pub pill: Slot,
    pub pill_top: f32,
    pub pill_height: f32,
    pub radius: f32,
    pub icon_top: f32,
    /// One per item, in order.
    pub slots: Vec<Slot>,
    /// How far from the pointer the swelling reaches.
    pub reach: f32,
    /// How far the swelling pushes things that are a full reach away.
    pub push: f32,
    pub dot: f32,
    pub dot_top: f32,
    /// Name labels stand on this line.
    pub label_bottom: f32,
    pub label_height: f32,
    /// How high a starting app's icon jumps.
    pub jump: f32,
    /// Space between the glass and the screen edge.
    pub lift: f32,
    /// How far the shadow around the glass reaches.
    pub shadow: f32,
    pub line: f32,
}

// Shares of the icon's side, measured on the macOS dock.
const GAP: f32 = 0.12;
const PADDING: f32 = 0.15;
const ROUNDING: f32 = 0.40;
const JUMP: f32 = 0.55;
/// How far the icons stand above the middle of the glass, which leaves room
/// under them for the dots of open apps.
const RAISE: f32 = 0.04;
/// How many icons to each side of the pointer swell.
const REACH: f32 = 3.0;

// Sizes at 100% display scale.
const LIFT: f32 = 8.0;
const SMALLEST_ICON: f32 = 16.0;
const DOT: f32 = 4.0;
const LABEL_HEIGHT: f32 = 26.0;
const LABEL_GAP: f32 = 12.0;
const HEADROOM: f32 = 4.0;
const SHADOW: f32 = 14.0;

/// Lays out a dock for these items on a screen `width` pixels wide. Icons
/// shrink when the swollen row would not fit, as they do on a Mac.
pub fn plan(width: f32, style: Style, kinds: &[Kind]) -> Plan {
    let smallest = (SMALLEST_ICON * style.scale).round();
    let mut icon = (style.icon * style.scale).round().max(smallest);
    loop {
        let plan = lay_out(width, icon, style, kinds);
        let widest = plan.pill.width + 2.0 * plan.push + 2.0 * plan.lift;
        if widest <= width || icon <= smallest {
            return plan;
        }
        icon = (icon * (width / widest).min(0.98)).floor().max(smallest);
    }
}

fn lay_out(width: f32, icon: f32, style: Style, kinds: &[Kind]) -> Plan {
    let scale = style.scale;
    let magnify = style.magnify.max(1.0);
    let gap = (icon * GAP).round();
    let padding = (icon * PADDING).round();
    let line = scale.round().max(1.0);
    let lift = (LIFT * scale).round();

    let side = |kind: &Kind| match kind {
        Kind::Icon => icon,
        Kind::Divider => gap + line,
    };
    let row: f32 = kinds.iter().map(side).sum::<f32>() + gap * kinds.len().saturating_sub(1) as f32;
    let pill_width = row.max(icon) + 2.0 * padding;
    let pill_left = ((width - pill_width) / 2.0).round();

    let mut slots = Vec::with_capacity(kinds.len());
    let mut left = pill_left + padding;
    for kind in kinds {
        slots.push(Slot { left, width: side(kind) });
        left += side(kind) + gap;
    }

    let reach = REACH * (icon + gap);
    let push = (magnify - 1.0) * reach / FRAC_PI_2;
    let jump = (icon * JUMP).round();
    let label_height = (LABEL_HEIGHT * scale).round();
    let label_gap = (LABEL_GAP * scale).round();
    let pill_height = icon + 2.0 * padding;
    // Room above the resting icons for the largest icon or the highest jump,
    // and for the label above that.
    let above = (icon * (magnify - 1.0)).max(jump).ceil();
    let raise = (icon * RAISE).round();
    let height =
        (HEADROOM * scale).round() + label_height + label_gap + above + raise + pill_height + lift;
    let icon_top = height - lift - padding - raise - icon;
    let dot = (DOT * scale).round();
    // A little above the middle of the space under the icon.
    let under = ((padding + raise - dot) / 2.0).round() - line;

    Plan {
        width,
        height,
        icon,
        gap,
        pill: Slot { left: pill_left, width: pill_width },
        pill_top: height - lift - pill_height,
        pill_height,
        radius: (pill_height * ROUNDING).round(),
        icon_top,
        slots,
        reach,
        push,
        dot,
        dot_top: icon_top + icon + under.max(0.0),
        label_bottom: icon_top - (icon * (magnify - 1.0)).ceil() - label_gap,
        label_height,
        jump,
        lift,
        shadow: (SHADOW * scale).round(),
        line,
    }
}

impl Plan {
    /// Where the resting position `x` goes when the row is swollen around
    /// `pointer`; `amount` runs from 0 (at rest) to 1 (fully swollen).
    ///
    /// The row is stretched like a rubber band pinned under the pointer:
    /// most there, less further away, and beyond `reach` everything is only
    /// pushed aside by `push`. The point under the pointer stays put, so the
    /// icon under it never slides away, and the whole row is always wider by
    /// the same amount while the pointer is well inside it.
    ///
    /// The compositor works this out itself from the same formula in
    /// `scene.rs`; this copy says what that formula must do, and is tested.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn warp(&self, x: f32, pointer: f32, amount: f32) -> f32 {
        x + amount * self.push * (((x - pointer) / self.reach).clamp(-1.0, 1.0) * FRAC_PI_2).sin()
    }

    /// The item under a pointer at `x`. The gaps between items count as part
    /// of the nearer one.
    pub fn hit(&self, x: f32) -> Option<usize> {
        let half = self.gap / 2.0;
        self.slots.iter().position(|slot| x >= slot.left - half && x < slot.left + slot.width + half)
    }

    /// Whether the pointer is on the dock: over the glass or between it and
    /// the screen edge.
    pub fn holds(&self, x: f32, y: f32) -> bool {
        x >= self.pill.left && x < self.pill.left + self.pill.width && y >= self.pill_top
    }

    /// The part of the window that is shown, and takes clicks, while the
    /// dock is at rest: the glass and the shadow around it. Left, top,
    /// right, bottom.
    pub fn rest(&self) -> (i32, i32, i32, i32) {
        (
            (self.pill.left - self.shadow) as i32,
            (self.pill_top - self.shadow / 2.0) as i32,
            (self.pill.left + self.pill.width + self.shadow) as i32,
            self.height as i32,
        )
    }

    /// How much of the screen's bottom the dock keeps free of other windows.
    pub fn strip(&self) -> i32 {
        (self.pill_height + 2.0 * self.lift) as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: Style = Style { icon: 52.0, magnify: 1.0, scale: 1.0 };
    const SWELLING: Style = Style { icon: 52.0, magnify: 2.0, scale: 1.0 };

    fn icons(count: usize) -> Vec<Kind> {
        vec![Kind::Icon; count]
    }

    #[test]
    fn the_glass_is_centred_and_lifted_off_the_edge() {
        let plan = plan(1920.0, PLAIN, &icons(8));
        assert_eq!(plan.pill.width, 8.0 * 52.0 + 7.0 * 6.0 + 16.0);
        assert_eq!(plan.pill.left, (1920.0 - plan.pill.width) / 2.0);
        assert_eq!(plan.pill_height, 68.0);
        assert_eq!(plan.pill_top + plan.pill_height, plan.height - 8.0);
        assert_eq!(plan.strip(), 84);
    }

    #[test]
    fn icons_stand_in_a_row_inside_the_glass() {
        let plan = plan(1920.0, PLAIN, &[Kind::Icon, Kind::Icon, Kind::Divider, Kind::Icon]);
        assert_eq!(plan.slots[0].left, plan.pill.left + 8.0);
        assert_eq!(plan.slots[1].left, plan.slots[0].left + 58.0);
        assert_eq!(plan.slots[2].width, 7.0);
        assert_eq!(plan.slots[3].left, plan.slots[2].left + 13.0);
        let last = plan.slots[3];
        assert_eq!(last.left + last.width + 8.0, plan.pill.left + plan.pill.width);
        // Icons stand 2 pixels above the middle, and the dot sits in the
        // space under them, nearer the icon than the edge of the glass.
        assert_eq!(plan.icon_top + 52.0 + 10.0, plan.pill_top + plan.pill_height);
        assert_eq!(plan.icon_top - plan.pill_top, 6.0);
        assert_eq!(plan.dot_top, plan.icon_top + 52.0 + 2.0);
        assert_eq!(plan.dot_top + plan.dot + 4.0, plan.pill_top + plan.pill_height);
    }

    #[test]
    fn everything_grows_with_the_display_scale() {
        let small = plan(1920.0, PLAIN, &icons(5));
        let large = plan(3840.0, Style { scale: 2.0, ..PLAIN }, &icons(5));
        assert_eq!(large.pill.width, small.pill.width * 2.0);
        assert_eq!(large.pill_height, small.pill_height * 2.0);
        // Each size is rounded to whole pixels on its own.
        assert!((large.height - small.height * 2.0).abs() <= 2.0);
        assert!((large.radius - small.radius * 2.0).abs() <= 1.0);
    }

    #[test]
    fn the_icon_under_the_pointer_swells_to_the_chosen_size() {
        let plan = plan(1920.0, SWELLING, &icons(9));
        let pointer = plan.slots[4].left + 26.0;
        let width = plan.warp(pointer + 0.5, pointer, 1.0) - plan.warp(pointer - 0.5, pointer, 1.0);
        assert!((width - 2.0).abs() < 0.001, "{width}");
        assert_eq!(plan.warp(pointer, pointer, 1.0), pointer);
    }

    #[test]
    fn swelling_never_reorders_and_fades_out_with_distance() {
        let plan = plan(1920.0, SWELLING, &icons(12));
        let pointer = plan.slots[5].left + 10.0;
        let mut before = f32::MIN;
        let mut sizes = Vec::new();
        for slot in &plan.slots {
            let left = plan.warp(slot.left, pointer, 1.0);
            let right = plan.warp(slot.left + slot.width, pointer, 1.0);
            assert!(left > before && right > left);
            before = right;
            sizes.push(right - left);
        }
        assert!(sizes[5] > sizes[4] && sizes[4] > sizes[3] && sizes[3] > sizes[2]);
        assert!((sizes[0] - 52.0).abs() < 0.01 && (sizes[11] - 52.0).abs() < 0.01);
    }

    #[test]
    fn the_row_keeps_one_width_while_the_pointer_is_well_inside() {
        let plan = plan(1920.0, SWELLING, &icons(12));
        let (left, right) = (plan.pill.left, plan.pill.left + plan.pill.width);
        let swollen = |pointer: f32| plan.warp(right, pointer, 1.0) - plan.warp(left, pointer, 1.0);
        let middle = (left + right) / 2.0;
        assert!((swollen(middle) - swollen(middle + 40.0)).abs() < 0.001);
        assert!((swollen(middle) - (plan.pill.width + 2.0 * plan.push)).abs() < 0.001);
        // With the pointer on an end, that end stays where it is.
        assert_eq!(plan.warp(right, right, 1.0), right);
        assert_eq!(plan.warp(left, left, 1.0), left);
    }

    #[test]
    fn at_rest_nothing_is_moved() {
        let plan = plan(1920.0, SWELLING, &icons(6));
        assert_eq!(plan.warp(700.0, 900.0, 0.0), 700.0);
        let off = super::plan(1920.0, PLAIN, &icons(6));
        assert_eq!(off.push, 0.0);
        assert_eq!(off.warp(700.0, 900.0, 1.0), 700.0);
    }

    #[test]
    fn the_pointer_finds_the_item_under_it() {
        let plan = plan(1920.0, PLAIN, &icons(4));
        assert_eq!(plan.hit(plan.slots[0].left + 1.0), Some(0));
        assert_eq!(plan.hit(plan.slots[2].left + 51.0), Some(2));
        // The gap is shared between its neighbours.
        assert_eq!(plan.hit(plan.slots[1].left + 52.0 + 2.0), Some(1));
        assert_eq!(plan.hit(plan.slots[1].left + 52.0 + 4.0), Some(2));
        assert_eq!(plan.hit(plan.pill.left - 30.0), None);

        assert!(plan.holds(plan.pill.left + 5.0, plan.height - 1.0));
        assert!(plan.holds(plan.pill.left + 5.0, plan.pill_top));
        assert!(!plan.holds(plan.pill.left + 5.0, plan.pill_top - 1.0));
        assert!(!plan.holds(plan.pill.left - 1.0, plan.pill_top + 5.0));
    }

    #[test]
    fn icons_shrink_instead_of_leaving_the_screen() {
        let plan = plan(1280.0, SWELLING, &icons(40));
        assert!(plan.icon < 52.0);
        assert!(plan.pill.width + 2.0 * plan.push + 2.0 * plan.lift <= 1280.0);
        assert!(plan.pill.left >= 0.0);
    }

    #[test]
    fn there_is_room_above_for_the_largest_icon_the_jump_and_the_label() {
        for style in [PLAIN, SWELLING] {
            let plan = plan(1920.0, style, &icons(3));
            let tallest = plan.icon * style.magnify;
            assert!(plan.label_bottom <= plan.icon_top + plan.icon - tallest);
            assert!(plan.label_bottom - plan.label_height >= 0.0);
            assert!(plan.icon_top - plan.jump >= 0.0);
        }
    }

    #[test]
    fn an_empty_dock_still_has_a_shape() {
        let plan = plan(1920.0, PLAIN, &[]);
        assert_eq!(plan.pill.width, 68.0);
        assert!(plan.slots.is_empty());
        assert_eq!(plan.hit(960.0), None);
    }
}
