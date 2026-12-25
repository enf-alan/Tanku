//! Pure geometry of the tab bar, in cells: which row or slot each tab gets
//! for a position, size and tab count. `TabBarState` builds the cells and
//! click areas from it, and the window reserves the space it asks for.

use config::{TabBarPosition, TAB_BAR_MIN_SIDE_WIDTH};
use std::ops::Range;

/// The space a bar has and how it is divided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabBarSpec {
    pub position: TabBarPosition,
    /// Width of the bar in cells.
    pub cols: usize,
    /// Height of the bar in rows of cells. For a top or bottom bar that is
    /// the rows its tabs wrap over; for a side bar, the rows that fit.
    pub rows: usize,
    /// Lines of one side tab.
    pub lines: usize,
    /// First tab shown in a side bar that is too short for all of them.
    pub first: usize,
}

/// A single row of `cols` cells.
impl From<usize> for TabBarSpec {
    fn from(cols: usize) -> Self {
        Self {
            position: TabBarPosition::Bottom,
            cols,
            rows: 1,
            lines: 1,
            first: 0,
        }
    }
}

/// Rows a top or bottom bar takes: what was asked for, but at most one per
/// tab, so a window with one tab does not lose three rows to it.
pub fn wrapped_rows(max_rows: usize, tabs: usize) -> usize {
    max_rows.min(tabs).max(1)
}

/// The tabs on each row. The first rows take the extra ones, since the last
/// row also holds the new-tab button.
pub fn wrap_tabs(tabs: usize, rows: usize) -> Vec<Range<usize>> {
    let rows = rows.max(1);
    let (base, extra) = (tabs / rows, tabs % rows);
    let mut start = 0;
    (0..rows)
        .map(|row| {
            let end = start + base + usize::from(row < extra);
            let range = start..end;
            start = end;
            range
        })
        .collect()
}

/// The slot under a point, or the nearest one: the closest row first, then
/// the closest tab in that row.
pub fn slot_at(slots: &[euclid::default::Rect<f32>], x: f32, y: f32) -> Option<usize> {
    let outside = |min: f32, max: f32, at: f32| (min - at).max(at - max).max(0.);
    let distance = |slot: &euclid::default::Rect<f32>| {
        (
            outside(slot.min_y(), slot.max_y(), y),
            outside(slot.min_x(), slot.max_x(), x),
        )
    };
    (0..slots.len()).min_by(|&a, &b| {
        let (a, b) = (distance(&slots[a]), distance(&slots[b]));
        a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
    })
}

/// Width of a side bar in cells: the wanted width, but never more than half
/// the window, so the terminal keeps at least as much room as the bar.
pub fn side_bar_cols(wanted: usize, window_cols: usize) -> usize {
    let half = (window_cols / 2).max(1);
    wanted.clamp(TAB_BAR_MIN_SIDE_WIDTH.min(half), half)
}

/// The tabs a side bar shows, from the top: each takes `lines` rows, the
/// new-tab button one row right under the last of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SideLayout {
    pub first: usize,
    pub visible: usize,
    pub total: usize,
    pub lines: usize,
    pub new_tab_row: Option<usize>,
}

impl SideLayout {
    pub fn new(
        tabs: usize,
        rows: usize,
        lines: usize,
        first: usize,
        show_new_tab_button: bool,
    ) -> Self {
        let lines = lines.max(1);
        let list_rows = rows.saturating_sub(usize::from(show_new_tab_button));
        // A window too short for one whole tab still shows one.
        let visible = (list_rows / lines).max(1).min(tabs);
        let first = first.min(tabs - visible);
        Self {
            first,
            visible,
            total: tabs,
            lines,
            new_tab_row: show_new_tab_button.then_some(visible * lines),
        }
    }

    pub fn overflows(&self) -> bool {
        self.visible < self.total
    }

    /// Row of a tab's first line, unless it is scrolled out of view.
    pub fn row_of(&self, tab_idx: usize) -> Option<usize> {
        (self.first..self.first + self.visible)
            .contains(&tab_idx)
            .then(|| (tab_idx - self.first) * self.lines)
    }

    /// The first tab to show so that `tab_idx` is in view, moving as little
    /// as possible.
    pub fn first_showing(&self, tab_idx: usize) -> usize {
        if tab_idx < self.first {
            tab_idx
        } else if tab_idx >= self.first + self.visible {
            (tab_idx + 1).saturating_sub(self.visible)
        } else {
            self.first
        }
    }

    pub fn scrolled(&self, delta: isize) -> usize {
        self.first
            .saturating_add_signed(delta)
            .min(self.total - self.visible)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COUNTS: [usize; 5] = [0, 1, 2, 7, 40];

    #[test]
    fn wrapped_rows_hold_every_tab_once_and_in_order() {
        for tabs in COUNTS {
            for max_rows in 1..=3 {
                let rows = wrapped_rows(max_rows, tabs);
                assert!(rows <= max_rows && rows <= tabs.max(1));
                let ranges = wrap_tabs(tabs, rows);
                assert_eq!(ranges.len(), rows);
                let order: Vec<usize> = ranges.iter().cloned().flatten().collect();
                assert_eq!(order, (0..tabs).collect::<Vec<_>>());
                let sizes: Vec<usize> = ranges.iter().map(|r| r.len()).collect();
                assert!(sizes.windows(2).all(|w| w[0] >= w[1] && w[0] - w[1] <= 1));
            }
        }
    }

    #[test]
    fn side_tabs_stack_without_gaps_above_the_new_tab_button() {
        for tabs in COUNTS {
            for lines in 1..=3 {
                for rows in [0, 1, 5, 30, 200] {
                    let layout = SideLayout::new(tabs, rows, lines, 0, true);
                    for (nth, tab) in (0..layout.visible).enumerate() {
                        assert_eq!(layout.row_of(tab), Some(nth * lines));
                    }
                    let button = layout.new_tab_row.unwrap();
                    assert_eq!(button, layout.visible * lines);
                    if rows > lines {
                        assert!(button < rows, "{} tabs of {} lines", tabs, lines);
                    }
                    assert_eq!(layout.overflows(), layout.visible < tabs);
                }
            }
        }
    }

    #[test]
    fn a_long_side_list_scrolls_just_far_enough() {
        let layout = SideLayout::new(40, 11, 1, 0, true);
        assert_eq!(layout.visible, 10);
        assert_eq!(layout.first_showing(5), 0);
        assert_eq!(layout.first_showing(10), 1);
        assert_eq!(layout.first_showing(39), 30);
        assert_eq!(layout.row_of(10), None);

        let layout = SideLayout::new(40, 11, 1, 30, true);
        assert_eq!(layout.row_of(30), Some(0));
        assert_eq!(layout.first_showing(12), 12);
        assert_eq!(layout.scrolled(5), 30);
        assert_eq!(layout.scrolled(-3), 27);
        assert_eq!(layout.scrolled(-99), 0);

        // Closing tabs never leaves the list scrolled past its end.
        assert_eq!(SideLayout::new(4, 11, 1, 30, true).first, 0);
        assert_eq!(SideLayout::new(12, 11, 1, 30, true).first, 2);
    }

    #[test]
    fn a_wrapped_drag_lands_in_the_slot_under_the_pointer() {
        // Two rows: three tabs of 100, then two of 140.
        let slot = |x: f32, y: f32, w: f32| euclid::rect(x, y, w, 20.);
        let slots = [
            slot(0., 500., 100.),
            slot(100., 500., 100.),
            slot(200., 500., 100.),
            slot(0., 520., 140.),
            slot(140., 520., 140.),
        ];
        assert_eq!(slot_at(&slots, 150., 510.), Some(1));
        assert_eq!(slot_at(&slots, 150., 530.), Some(4));
        assert_eq!(slot_at(&slots, 20., 530.), Some(3));
        // Over the new-tab button, and well outside the bar.
        assert_eq!(slot_at(&slots, 295., 530.), Some(4));
        assert_eq!(slot_at(&slots, 250., 100.), Some(2));
        assert_eq!(slot_at(&slots, -40., 900.), Some(3));
        assert_eq!(slot_at(&[], 0., 0.), None);
    }

    #[test]
    fn side_width_stays_between_twelve_cells_and_half_the_window() {
        assert_eq!(side_bar_cols(24, 200), 24);
        assert_eq!(side_bar_cols(3, 200), 12);
        assert_eq!(side_bar_cols(500, 200), 100);
        assert_eq!(side_bar_cols(24, 30), 15);
        assert_eq!(side_bar_cols(24, 10), 5);
        assert_eq!(side_bar_cols(24, 0), 1);
    }
}
