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

/// One window in the row of previews: a title over a small picture of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub left: f32,
    pub width: f32,
    /// The picture, as large as fits its frame without changing its
    /// proportions: left, top, width, height.
    pub picture: (f32, f32, f32, f32),
}

/// The row of an app's windows shown above its icon. Everything is in
/// pixels from the top left of the row's own window, which is larger than
/// the glass by `margin` on each side, for the shadow.
#[derive(Clone, Debug, PartialEq)]
pub struct Previews {
    pub width: f32,
    pub height: f32,
    pub margin: f32,
    pub radius: f32,
    /// The cards' top and height; the pointer lights the whole card.
    pub top: f32,
    pub tall: f32,
    /// Space between a card's edge and what is in it.
    pub inset: f32,
    pub title_top: f32,
    pub title_height: f32,
    /// The button that closes the window, at the end of its title.
    pub button: f32,
    pub cards: Vec<Card>,
}

// Sizes of the previews at 100% display scale.
const PREVIEW_EDGE: f32 = 8.0;
const CARD_INSET: f32 = 8.0;
const CARD_GAP: f32 = 2.0;
const TITLE: f32 = 20.0;
const TITLE_GAP: f32 = 6.0;
const PICTURE: f32 = 116.0;
/// A picture's frame is at most this many times as wide as it is tall, and
/// at least this many.
const WIDEST: f32 = 1.7;
const NARROWEST: f32 = 0.9;
/// Pictures get this much smaller, at most, to fit many windows in.
const SMALLEST_PICTURE: f32 = 0.5;
const PREVIEW_ROUNDING: f32 = 16.0;

/// Lays out previews of windows with these sizes, in a row at most `room`
/// wide. Windows that do not fit even with small pictures are left out.
pub fn previews(windows: &[(f32, f32)], scale: f32, room: f32) -> Previews {
    let px = |length: f32| (length * scale).round();
    let (margin, edge, inset, gap) = (px(SHADOW), px(PREVIEW_EDGE), px(CARD_INSET), px(CARD_GAP));
    let frames = |tall: f32, count: usize| -> Vec<f32> {
        windows[..count]
            .iter()
            .map(|&(wide, high)| (tall * wide / high.max(1.0)).clamp(tall * NARROWEST, tall * WIDEST).round())
            .collect()
    };
    let across = |frames: &[f32]| {
        2.0 * (margin + edge)
            + frames.iter().map(|frame| frame + 2.0 * inset).sum::<f32>()
            + gap * frames.len().saturating_sub(1) as f32
    };

    let mut count = windows.len();
    let mut tall = px(PICTURE);
    let wanted = across(&frames(tall, count));
    if wanted > room {
        // The cards' own edges do not shrink, the pictures do.
        let fixed = wanted - frames(tall, count).iter().sum::<f32>();
        let share = ((room - fixed) / (wanted - fixed)).clamp(SMALLEST_PICTURE, 1.0);
        tall = (tall * share).floor();
        while count > 1 && across(&frames(tall, count)) > room {
            count -= 1;
        }
    }

    let top = margin + edge;
    let title_height = px(TITLE);
    let picture_top = top + inset + title_height + px(TITLE_GAP);
    let mut left = margin + edge;
    let mut cards = Vec::with_capacity(count);
    for (frame, &(wide, high)) in frames(tall, count).into_iter().zip(windows) {
        let fit = (frame / wide.max(1.0)).min(tall / high.max(1.0));
        let (wide, high) = ((wide * fit).round(), (high * fit).round());
        cards.push(Card {
            left,
            width: frame + 2.0 * inset,
            picture: (
                left + inset + ((frame - wide) / 2.0).round(),
                picture_top + ((tall - high) / 2.0).round(),
                wide,
                high,
            ),
        });
        left += frame + 2.0 * inset + gap;
    }
    Previews {
        width: left - gap + edge + margin,
        height: picture_top + tall + inset + edge + margin,
        margin,
        radius: px(PREVIEW_ROUNDING),
        top,
        tall: picture_top + tall + inset - top,
        inset,
        title_top: top + inset,
        title_height,
        button: px(14.0),
        cards,
    }
}

impl Previews {
    /// The card under a pointer at `x`, `y`.
    pub fn hit(&self, x: f32, y: f32) -> Option<usize> {
        if y < self.top || y >= self.top + self.tall {
            return None;
        }
        self.cards.iter().position(|card| x >= card.left && x < card.left + card.width)
    }

    /// Where a card's close button is: left, top.
    pub fn button_at(&self, card: &Card) -> (f32, f32) {
        (
            card.left + card.width - self.inset - self.button,
            self.title_top + ((self.title_height - self.button) / 2.0).round(),
        )
    }

    /// Whether a pointer at `x`, `y` is on a card's close button, with a
    /// little to spare around it.
    pub fn on_button(&self, card: &Card, x: f32, y: f32) -> bool {
        let (left, top) = self.button_at(card);
        let spare = self.inset / 2.0;
        x >= left - spare && x < left + self.button + spare && y >= top - spare && y < top + self.button + spare
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previews_stand_side_by_side_inside_their_window() {
        let row = previews(&[(1200.0, 800.0), (600.0, 900.0)], 1.0, 1900.0);
        assert_eq!(row.cards.len(), 2);
        // Three to two keeps its shape; a tall window gets the narrowest frame.
        assert_eq!(row.cards[0].picture, (30.0, 56.0, 174.0, 116.0));
        assert_eq!(row.cards[0].width, 174.0 + 16.0);
        assert_eq!(row.cards[1].left, row.cards[0].left + row.cards[0].width + 2.0);
        assert_eq!(row.cards[1].picture.2, 77.0);
        assert_eq!(row.cards[1].width, 104.0 + 16.0);
        let last = &row.cards[1];
        assert_eq!(row.width, last.left + last.width + 8.0 + 14.0);
        assert_eq!(row.height, 56.0 + 116.0 + 8.0 + 8.0 + 14.0);
        for card in &row.cards {
            let (left, top, wide, high) = card.picture;
            assert!(left >= card.left + row.inset && left + wide <= card.left + card.width - row.inset);
            assert!(top >= row.title_top + row.title_height && top + high <= row.top + row.tall - row.inset);
        }
    }

    #[test]
    fn the_pointer_finds_cards_and_their_close_buttons() {
        let row = previews(&[(1200.0, 800.0), (1200.0, 800.0)], 1.0, 1900.0);
        let second = &row.cards[1];
        assert_eq!(row.hit(second.left + 5.0, row.top + 5.0), Some(1));
        assert_eq!(row.hit(second.left + 5.0, row.top - 1.0), None);
        assert_eq!(row.hit(5.0, row.top + 5.0), None);
        let (left, top) = row.button_at(second);
        assert!(row.on_button(second, left + 7.0, top + 7.0));
        assert!(!row.on_button(second, second.left + 20.0, top + 7.0));
        assert!(left + row.button <= second.left + second.width - row.inset);
    }

    #[test]
    fn many_windows_get_smaller_pictures_and_then_fewer() {
        let windows = vec![(1600.0, 900.0); 6];
        let roomy = previews(&windows, 1.0, 1900.0);
        let tight = previews(&windows, 1.0, 1000.0);
        assert_eq!(tight.cards.len(), 6);
        assert!(tight.cards[0].picture.3 < roomy.cards[0].picture.3);
        assert!(tight.width <= 1000.0);
        let crowded = previews(&vec![(1600.0, 900.0); 30], 1.0, 1000.0);
        assert!(crowded.cards.len() < 30 && !crowded.cards.is_empty());
        assert!(crowded.width <= 1000.0);
    }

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
