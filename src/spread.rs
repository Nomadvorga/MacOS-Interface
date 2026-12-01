//! Mission Control's layout: every open window made smaller and set out
//! side by side, so that all of them can be seen at once. No Windows code
//! here, so the tests run on any machine.
//!
//! Everything is in screen pixels.

use crate::flight::Area;

// Sizes at 100% display scale.
/// Kept free along the top, for the name of the desktop.
const HEAD: f32 = 56.0;
/// Kept free along the sides and the bottom.
const SIDE: f32 = 48.0;
const FOOT: f32 = 44.0;
/// Between windows that stand side by side, and between rows; the rows
/// leave room for the name of the window the pointer is on.
const ACROSS: f32 = 36.0;
const DOWN: f32 = 52.0;
/// However few windows there are, none is shown larger than this share of
/// its size.
const LARGEST: f32 = 0.78;
const MOST_ROWS: usize = 8;

/// Windows set out in rows: which windows stand in each row, from left to
/// right, and the share of its size every one of them is shown at.
struct Rows {
    rows: Vec<Vec<usize>>,
    share: f32,
}

fn middle(window: &Area) -> (f32, f32) {
    ((window.left + window.right) / 2.0, (window.top + window.bottom) / 2.0)
}

/// Sets the windows out in `count` rows inside a space this wide and
/// tall. Windows that are higher up on the screen go to higher rows, and
/// each row keeps its windows in their order from left to right, so that
/// every window ends up near where it was.
fn rows(windows: &[Area], count: usize, wide: f32, tall: f32, across: f32, down: f32) -> Rows {
    let mut order: Vec<usize> = (0..windows.len()).collect();
    order.sort_by(|&one, &other| middle(&windows[one]).1.total_cmp(&middle(&windows[other]).1));
    let (each, spare) = (windows.len() / count, windows.len() % count);
    let mut rows = Vec::with_capacity(count);
    let mut rest = order.as_slice();
    for row in 0..count {
        let (now, later) = rest.split_at(each + usize::from(row < spare));
        let mut now = now.to_vec();
        now.sort_by(|&one, &other| middle(&windows[one]).0.total_cmp(&middle(&windows[other]).0));
        rows.push(now);
        rest = later;
    }

    let mut share = LARGEST;
    let mut heights = 0.0;
    for row in &rows {
        let width: f32 = row.iter().map(|&window| windows[window].width()).sum();
        let gaps = across * row.len().saturating_sub(1) as f32;
        share = share.min((wide - gaps) / width.max(1.0));
        heights += row.iter().map(|&window| windows[window].height()).fold(0.0, f32::max);
    }
    share = share.min((tall - down * (count - 1) as f32) / heights.max(1.0));
    Rows { rows, share: share.max(0.01) }
}

/// Where each of these windows goes when all of them are set out inside
/// `room`, in the order they were given. All are made smaller by the same
/// share, so that a large window stays larger than a small one.
pub fn spread(windows: &[Area], room: Area, scale: f32) -> Vec<Area> {
    if windows.is_empty() {
        return Vec::new();
    }
    let px = |length: f32| (length * scale).round();
    let (across, down) = (px(ACROSS), px(DOWN));
    let left = room.left + px(SIDE);
    let top = room.top + px(HEAD);
    let wide = (room.width() - 2.0 * px(SIDE)).max(1.0);
    let tall = (room.height() - px(HEAD) - px(FOOT)).max(1.0);

    // As many rows as shows the windows largest.
    let best = (1..=windows.len().min(MOST_ROWS))
        .map(|count| rows(windows, count, wide, tall, across, down))
        .reduce(|best, next| if next.share > best.share + 0.001 { next } else { best })
        .expect("at least one row");

    let share = best.share;
    let height = |row: &Vec<usize>| row.iter().map(|&window| windows[window].height()).fold(0.0, f32::max) * share;
    let all: f32 = best.rows.iter().map(height).sum::<f32>() + down * (best.rows.len() - 1) as f32;
    let mut places = vec![room; windows.len()];
    let mut row_top = top + (tall - all) / 2.0;
    for row in &best.rows {
        let row_tall = height(row);
        let width: f32 = row.iter().map(|&window| windows[window].width() * share).sum::<f32>()
            + across * row.len().saturating_sub(1) as f32;
        let mut x = left + (wide - width) / 2.0;
        for &window in row {
            let (w, h) = (windows[window].width() * share, windows[window].height() * share);
            let y = row_top + (row_tall - h) / 2.0;
            places[window] =
                Area { left: x.round(), top: y.round(), right: (x + w).round(), bottom: (y + h).round() };
            x += w + across;
        }
        row_top += row_tall + down;
    }
    places
}

/// The window under a pointer at `x`, `y`, the last of them first, as the
/// last is drawn over the others.
pub fn hit(places: &[Area], x: f32, y: f32) -> Option<usize> {
    places.iter().rposition(|place| x >= place.left && x < place.right && y >= place.top && y < place.bottom)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Area = Area { left: 0.0, top: 30.0, right: 1920.0, bottom: 1000.0 };

    fn window(left: f32, top: f32, wide: f32, tall: f32) -> Area {
        Area { left, top, right: left + wide, bottom: top + tall }
    }

    fn apart(one: &Area, other: &Area) -> bool {
        one.right <= other.left || other.right <= one.left || one.bottom <= other.top || other.bottom <= one.top
    }

    fn check(windows: &[Area]) -> Vec<Area> {
        let places = spread(windows, ROOM, 1.0);
        assert_eq!(places.len(), windows.len());
        let share = places[0].width() / windows[0].width();
        for (index, (place, window)) in places.iter().zip(windows).enumerate() {
            assert!(place.left >= ROOM.left && place.right <= ROOM.right, "{index} is off the side");
            assert!(place.top >= ROOM.top + 50.0 && place.bottom <= ROOM.bottom, "{index} is off the room");
            assert!((place.width() / window.width() - share).abs() < 0.01, "{index} has its own share");
            assert!((place.height() / window.height() - share).abs() < 0.01, "{index} lost its shape");
            for other in &places[index + 1..] {
                assert!(apart(place, other), "{index} overlaps another");
            }
        }
        places
    }

    #[test]
    fn a_lone_window_gets_smaller_and_stays_in_the_middle() {
        let places = check(&[window(0.0, 30.0, 1920.0, 970.0)]);
        assert!(places[0].width() < 1920.0 * 0.8);
        let (x, _) = middle(&places[0]);
        assert!((x - 960.0).abs() < 1.0);
    }

    #[test]
    fn windows_on_top_of_each_other_are_set_side_by_side() {
        let places = check(&[window(100.0, 100.0, 800.0, 600.0), window(150.0, 140.0, 800.0, 600.0)]);
        // The one further left stays on the left.
        assert!(places[0].right <= places[1].left);
    }

    #[test]
    fn many_windows_stand_in_rows_near_where_they_were() {
        let windows = [
            window(1000.0, 500.0, 700.0, 450.0),
            window(50.0, 60.0, 900.0, 500.0),
            window(900.0, 40.0, 1000.0, 400.0),
            window(100.0, 520.0, 600.0, 440.0),
            window(600.0, 300.0, 500.0, 400.0),
            window(20.0, 30.0, 1900.0, 960.0),
        ];
        let places = check(&windows);
        // The upper left one ends up left of the upper right one and above
        // the lower ones.
        assert!(middle(&places[1]).0 < middle(&places[2]).0);
        assert!(middle(&places[1]).1 < middle(&places[3]).1);
        assert!(middle(&places[2]).1 < middle(&places[0]).1);
    }

    #[test]
    fn a_crowd_still_fits() {
        let windows: Vec<Area> =
            (0..23).map(|index| window(index as f32 * 40.0, 30.0 + index as f32 * 20.0, 900.0, 600.0)).collect();
        check(&windows);
    }

    #[test]
    fn everything_grows_with_the_display_scale() {
        let room = Area { left: 0.0, top: 60.0, right: 3840.0, bottom: 2000.0 };
        let places = spread(&[window(0.0, 60.0, 3840.0, 1940.0)], room, 2.0);
        assert!(places[0].top >= 60.0 + 112.0);
        assert!(places[0].bottom <= 2000.0 - 88.0);
    }

    #[test]
    fn the_pointer_finds_the_window_under_it() {
        let places = [window(100.0, 100.0, 300.0, 200.0), window(500.0, 100.0, 300.0, 200.0)];
        assert_eq!(hit(&places, 150.0, 150.0), Some(0));
        assert_eq!(hit(&places, 799.0, 299.0), Some(1));
        assert_eq!(hit(&places, 450.0, 150.0), None);
        assert_eq!(hit(&[], 1.0, 1.0), None);
    }
}
