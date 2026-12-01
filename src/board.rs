//! Launchpad's layout: a search line above a grid of apps on a pane of
//! glass, and which apps a search finds. No Windows code here, so the
//! tests run on any machine.
//!
//! Positions are in pixels from the top left of Launchpad's own window,
//! which is larger than the glass by `margin` on each side, for the shadow.

#[derive(Clone, Debug, PartialEq)]
pub struct Board {
    pub width: f32,
    pub height: f32,
    pub margin: f32,
    pub radius: f32,
    /// How tall the search line at the top of the glass is.
    pub search: f32,
    /// Space between the glass's sides and the grid.
    pub edge: f32,
    pub columns: usize,
    /// Rows that fit without scrolling.
    pub rows: usize,
    /// One app's place in the grid: width and height.
    pub cell: (f32, f32),
    pub icon: f32,
    /// Where an icon starts inside its cell, from the cell's top.
    pub icon_top: f32,
    /// Where the name under it starts, and how tall its line is.
    pub name_top: f32,
    pub name_height: f32,
    /// The part of the window the grid shows through: left, top, width,
    /// height.
    pub view: (f32, f32, f32, f32),
}

// Sizes at 100% display scale.
const MARGIN: f32 = 26.0;
const ROUNDING: f32 = 28.0;
const SEARCH: f32 = 58.0;
const EDGE: f32 = 16.0;
const CELL: (f32, f32) = (104.0, 108.0);
const ICON: f32 = 62.0;
const ICON_TOP: f32 = 10.0;
const NAME_GAP: f32 = 7.0;
const NAME: f32 = 18.0;
const FOOT: f32 = 10.0;
const COLUMNS: usize = 7;
const ROWS: usize = 4;
const FEWEST_COLUMNS: usize = 3;
const FEWEST_ROWS: usize = 2;

/// Lays Launchpad out for a screen with this much free room.
pub fn board(scale: f32, room: (f32, f32)) -> Board {
    let px = |length: f32| (length * scale).round();
    let (margin, edge, search, foot) = (px(MARGIN), px(EDGE), px(SEARCH), px(FOOT));
    let cell = (px(CELL.0), px(CELL.1));
    let fit = |room: f32, taken: f32, each: f32, most: usize, fewest: usize| {
        (((room - taken) / each).floor() as usize).clamp(fewest, most)
    };
    let columns = fit(room.0, 2.0 * edge, cell.0, COLUMNS, FEWEST_COLUMNS);
    let rows = fit(room.1, search + foot, cell.1, ROWS, FEWEST_ROWS);
    let wide = columns as f32 * cell.0;
    let tall = rows as f32 * cell.1;
    Board {
        width: 2.0 * margin + 2.0 * edge + wide,
        height: 2.0 * margin + search + tall + foot,
        margin,
        radius: px(ROUNDING),
        search,
        edge,
        columns,
        rows,
        cell,
        icon: px(ICON),
        icon_top: px(ICON_TOP),
        name_top: px(ICON_TOP + ICON + NAME_GAP),
        name_height: px(NAME),
        view: (margin + edge, margin + search, wide, tall),
    }
}

impl Board {
    /// Where the cell of the app at `index` starts on the sheet of all
    /// apps, which slides up and down behind the view.
    pub fn place(&self, index: usize) -> (f32, f32) {
        ((index % self.columns) as f32 * self.cell.0, (index / self.columns) as f32 * self.cell.1)
    }

    /// How far the sheet can slide up when it holds `count` apps.
    pub fn furthest(&self, count: usize) -> f32 {
        let rows = count.div_ceil(self.columns);
        (rows.saturating_sub(self.rows)) as f32 * self.cell.1
    }

    /// The app under a pointer at `x`, `y` in the window, with the sheet
    /// slid up by `slid` and `count` apps on it.
    pub fn hit(&self, x: f32, y: f32, slid: f32, count: usize) -> Option<usize> {
        let (left, top, wide, tall) = self.view;
        if x < left || x >= left + wide || y < top || y >= top + tall {
            return None;
        }
        let column = ((x - left) / self.cell.0) as usize;
        let row = ((y - top + slid) / self.cell.1) as usize;
        Some(row * self.columns + column).filter(|&index| column < self.columns && index < count)
    }

    /// How far the sheet must be slid up for the app at `index` to be in
    /// view, moving it as little as possible from `slid`.
    pub fn reveal(&self, index: usize, slid: f32) -> f32 {
        let top = self.place(index).1;
        slid.clamp(top + self.cell.1 - self.view.3, top)
    }
}

/// The apps a search for `query` finds among `names`, best first: names
/// that start with it, then names with a word that starts with it, then
/// names that hold it anywhere. Without a query, every app in order.
pub fn find(names: &[String], query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return (0..names.len()).collect();
    }
    let mut found: Vec<(u8, usize)> = names
        .iter()
        .enumerate()
        .filter_map(|(index, name)| {
            let name = name.to_lowercase();
            let rank = if name.starts_with(&query) {
                0
            } else if name.split(|letter: char| !letter.is_alphanumeric()).any(|word| word.starts_with(&query)) {
                1
            } else if name.contains(&query) {
                2
            } else {
                return None;
            };
            Some((rank, index))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, index)| index).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_fills_the_glass_under_the_search_line() {
        let board = board(1.0, (1920.0, 1000.0));
        assert_eq!((board.columns, board.rows), (7, 4));
        let (left, top, wide, tall) = board.view;
        assert_eq!(left, board.margin + board.edge);
        assert_eq!(top, board.margin + board.search);
        assert_eq!(left + wide + board.edge + board.margin, board.width);
        assert!(top + tall < board.height - board.margin);
        assert!(board.icon_top + board.icon < board.name_top);
        assert!(board.name_top + board.name_height <= board.cell.1);
    }

    #[test]
    fn a_small_screen_gets_fewer_columns_and_rows() {
        let small = board(1.0, (640.0, 420.0));
        assert!(small.columns < 7 && small.columns >= 3);
        assert!(small.rows < 4 && small.rows >= 2);
        assert!(small.width <= 640.0 + 2.0 * small.margin);
        let large = board(2.0, (3840.0, 2000.0));
        assert_eq!(large.cell, (208.0, 216.0));
        assert_eq!(large.icon, 124.0);
    }

    #[test]
    fn apps_stand_in_rows_and_the_pointer_finds_them() {
        let board = board(1.0, (1920.0, 1000.0));
        assert_eq!(board.place(0), (0.0, 0.0));
        assert_eq!(board.place(8), (board.cell.0, board.cell.1));
        let (left, top, ..) = board.view;
        assert_eq!(board.hit(left + 1.0, top + 1.0, 0.0, 30), Some(0));
        assert_eq!(board.hit(left + board.cell.0 * 1.5, top + board.cell.1 * 1.5, 0.0, 30), Some(8));
        // Slid up by one row, the same place holds the app a row further.
        assert_eq!(board.hit(left + board.cell.0 * 1.5, top + board.cell.1 * 1.5, board.cell.1, 30), Some(15));
        assert_eq!(board.hit(left + board.cell.0 * 1.5, top + board.cell.1 * 1.5, 0.0, 5), None);
        assert_eq!(board.hit(left - 2.0, top + 1.0, 0.0, 30), None);
        assert_eq!(board.hit(left + 1.0, top - 2.0, 0.0, 30), None);
    }

    #[test]
    fn the_sheet_slides_only_as_far_as_its_last_row() {
        let board = board(1.0, (1920.0, 1000.0));
        assert_eq!(board.furthest(28), 0.0);
        assert_eq!(board.furthest(29), board.cell.1);
        assert_eq!(board.furthest(0), 0.0);
        // An app below the view is brought to its lower edge, one above it
        // to its upper edge, and one in view stays where it is.
        assert_eq!(board.reveal(28, 0.0), board.cell.1);
        assert_eq!(board.reveal(0, board.cell.1 * 2.0), 0.0);
        assert_eq!(board.reveal(8, 0.0), 0.0);
    }

    #[test]
    fn a_search_puts_the_best_match_first() {
        let names: Vec<String> =
            ["Calculator", "Notepad", "Paint", "Sticky Notes", "OneNote", "Калькулятор"].map(String::from).to_vec();
        assert_eq!(find(&names, ""), vec![0, 1, 2, 3, 4, 5]);
        assert_eq!(find(&names, "not"), vec![1, 3, 4]);
        assert_eq!(find(&names, "  PAI "), vec![2]);
        assert_eq!(find(&names, "каль"), vec![5]);
        assert!(find(&names, "zzz").is_empty());
    }
}
