//! Where the tab bar sits in the window. A top or bottom bar takes rows of
//! height; a left or right bar is a column that counts as part of the window
//! border (`get_os_border`), so everything placed inside the border, from the
//! terminal grid to mouse coordinates, moves over by itself.

use super::render::borders::integrated_buttons_top_inset;
use super::{TermWindow, UIItem, UIItemType};
use crate::tab_layout::{side_bar_cols, wrapped_rows, SideLayout, TabBarSpec};
use crate::utilsprites::RenderMetrics;
use ::window::{MouseCursor, MouseEvent, MouseEventKind, MousePress, ULength, WindowOps};
use config::{Config, TabBarPosition};

/// From the integrated-buttons inset down to the first side tab, so the list
/// starts below the traffic lights.
const LIST_BELOW_BUTTONS_POINTS: f32 = 12.;
/// How far to either side of the inner edge a press grabs it.
const EDGE_GRAB_POINTS: f32 = 4.;

#[derive(Default)]
pub(crate) struct SideBarState {
    /// First tab shown while the list is too long for the window.
    first: usize,
    /// Active tab, tab count and tabs that fit when the active tab was last
    /// brought into view. While they stay the same, the list stays where the
    /// wheel left it.
    revealed: Option<(usize, usize, usize)>,
    /// Width in cells while the edge is dragged, until the saved choice
    /// arrives with the config reload.
    drag_cols: Option<usize>,
}

/// A side bar in window pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SideBarArea {
    pub x: f32,
    pub width: f32,
    /// The column runs from here...
    pub top: f32,
    /// ...and the tabs start here, below the traffic lights.
    pub list_top: f32,
    pub bottom: f32,
}

/// Width of a side bar in pixels, 0 when there is none.
pub(super) fn side_bar_pixel_width(
    config: &Config,
    show_tab_bar: bool,
    drag_cols: Option<usize>,
    window_cols: usize,
    render_metrics: &RenderMetrics,
) -> usize {
    if !show_tab_bar || !config.tab_bar_position().is_side() {
        return 0;
    }
    side_bar_cols(drag_cols.unwrap_or(config.tab_bar_side_width), window_cols)
        * render_metrics.cell_size.width.max(1) as usize
}

pub(super) fn add_side_bar(
    border: &mut ::window::parameters::Border,
    position: TabBarPosition,
    width: usize,
) {
    if position == TabBarPosition::Right {
        border.right += ULength::new(width);
    } else {
        border.left += ULength::new(width);
    }
}

impl TermWindow {
    pub(crate) fn side_tab_bar_visible(&self) -> bool {
        self.show_tab_bar && self.config.tab_bar_position().is_side()
    }

    /// A top or bottom bar is shown.
    pub(crate) fn row_tab_bar_visible(&self) -> bool {
        self.show_tab_bar && !self.config.tab_bar_position().is_side()
    }

    pub(crate) fn bottom_tab_bar_visible(&self) -> bool {
        self.show_tab_bar && self.config.tab_bar_position() == TabBarPosition::Bottom
    }

    fn window_cols(&self) -> usize {
        self.dimensions.pixel_width / self.render_metrics.cell_size.width.max(1) as usize
    }

    /// The window border including a side bar, for a window of `window_cols`
    /// cells.
    pub(super) fn border_for_window_cols(
        &self,
        window_cols: usize,
    ) -> ::window::parameters::Border {
        let mut border = self.window_frame_border();
        let width = side_bar_pixel_width(
            &self.config,
            self.show_tab_bar,
            self.side_bar.drag_cols,
            window_cols,
            &self.render_metrics,
        );
        add_side_bar(&mut border, self.config.tab_bar_position(), width);
        border
    }

    /// Space the window keeps around its content: the frame, the title bar
    /// strip and a side tab bar.
    pub fn get_os_border(&self) -> ::window::parameters::Border {
        self.border_for_window_cols(self.window_cols())
    }

    pub(crate) fn side_bar_area(&self) -> Option<SideBarArea> {
        if !self.side_tab_bar_visible() {
            return None;
        }
        let frame = self.window_frame_border();
        let width = side_bar_pixel_width(
            &self.config,
            true,
            self.side_bar.drag_cols,
            self.window_cols(),
            &self.render_metrics,
        ) as f32;
        let window_width = self.dimensions.pixel_width as f32;
        let x = if self.config.tab_bar_position() == TabBarPosition::Right {
            window_width - frame.right.get() as f32 - width
        } else {
            frame.left.get() as f32
        };
        let frame_top = frame.top.get() as f32;
        let has_buttons = integrated_buttons_top_inset(
            &self.config,
            self.effective_layout_window_state(),
            false,
            self.dimensions.dpi as f32,
        ) > 0;
        let (top, list_top) = if has_buttons {
            // The column runs up beside the title bar strip.
            let gap = LIST_BELOW_BUTTONS_POINTS * self.dimensions.dpi as f32 / 72.;
            (0., (frame_top + gap).round())
        } else {
            (frame_top, frame_top)
        };
        Some(SideBarArea {
            x,
            width,
            top,
            list_top,
            bottom: self.dimensions.pixel_height as f32 - frame.bottom.get() as f32,
        })
    }

    /// Left and right edges of what a side bar leaves of the window.
    pub(crate) fn beside_side_bar(&self) -> (f32, f32) {
        let window_width = self.dimensions.pixel_width as f32;
        match self.side_bar_area() {
            None => (0., window_width),
            Some(bar) if self.config.tab_bar_position() == TabBarPosition::Right => (0., bar.x),
            Some(bar) => (bar.x + bar.width, window_width),
        }
    }

    pub(super) fn tab_bar_spec(&self) -> TabBarSpec {
        let cell_width = self.render_metrics.cell_size.width.max(1) as usize;
        let cell_height = self.render_metrics.cell_size.height.max(1) as usize;
        match self.side_bar_area() {
            Some(bar) => TabBarSpec {
                position: self.config.tab_bar_position(),
                cols: bar.width as usize / cell_width,
                rows: (bar.bottom - bar.list_top).max(0.) as usize / cell_height,
                lines: self.config.tab_bar_side_lines,
                first: self.side_bar.first,
            },
            None => TabBarSpec {
                rows: self.tab_bar_rows,
                ..TabBarSpec::from(self.window_cols())
            },
        }
    }

    /// The cell of the tab bar under the pointer, as (column, row).
    pub(super) fn tab_bar_mouse_cell(&self) -> Option<(usize, usize)> {
        let cell = self.render_metrics.cell_size;
        let bounds = match self.side_bar_area() {
            Some(bar) => euclid::rect(
                bar.x,
                bar.list_top,
                bar.width,
                (bar.bottom - bar.list_top).max(0.),
            ),
            None => {
                let height = self.tab_bar_pixel_height().unwrap_or(0.);
                euclid::rect(0., self.tab_bar_y(height), f32::MAX, height)
            }
        };
        let (col, row) = self.mouse.tab_bar_mouse_cell(
            bounds,
            cell.width.max(1) as usize,
            cell.height.max(1) as usize,
            self.config.use_fancy_tab_bar,
        )?;
        // Side tabs span the bar, so the column changes nothing there.
        Some(if self.side_tab_bar_visible() {
            (0, row)
        } else {
            (col, row)
        })
    }

    /// Rows a top or bottom bar wraps its tabs over now.
    pub(super) fn wanted_tab_bar_rows(&self, tabs: usize) -> usize {
        if self.config.use_fancy_tab_bar {
            1
        } else if !self.config.tab_bar_fill_width {
            // Tabs that keep their own width start another row only when the
            // ones they have are full.
            let needed = tabs * self.config.tab_max_width.max(1);
            wrapped_rows(
                self.config
                    .tab_bar_rows
                    .min(needed.div_ceil(self.window_cols().max(1))),
                tabs,
            )
        } else {
            wrapped_rows(self.config.tab_bar_rows, tabs)
        }
    }

    fn side_layout(&self, tabs: usize) -> SideLayout {
        let spec = self.tab_bar_spec();
        SideLayout::new(
            tabs,
            spec.rows,
            spec.lines,
            spec.first,
            self.config.show_new_tab_button_in_tab_bar,
        )
    }

    /// Scrolls a side bar to the active tab when that tab, the number of tabs
    /// or the room for them changed.
    pub(super) fn reveal_active_side_tab(&mut self, active: usize, tabs: usize) {
        if !self.side_tab_bar_visible() {
            self.side_bar.revealed = None;
            return;
        }
        let layout = self.side_layout(tabs);
        let now = (active, tabs, layout.visible);
        self.side_bar.first = if self.side_bar.revealed.replace(now) == Some(now) {
            layout.first
        } else {
            layout.first_showing(active)
        };
    }

    /// Scrolls the list by whole tabs. Returns whether it moved.
    pub(super) fn scroll_side_bar(&mut self, delta: isize) -> bool {
        let Some(layout) = self.tab_bar.side().copied() else {
            return false;
        };
        let first = layout.scrolled(delta);
        if first == self.side_bar.first {
            return false;
        }
        self.side_bar.first = first;
        self.update_title_impl();
        true
    }

    /// The wheel over a side bar scrolls its list. Returns whether the
    /// pointer was over the bar, which then keeps the event.
    pub(super) fn wheel_over_side_bar(&mut self, event: &MouseEvent) -> bool {
        let Some(bar) = self.side_bar_area() else {
            return false;
        };
        let x = event.coords.x as f32;
        if x < bar.x || x >= bar.x + bar.width {
            return false;
        }
        if let MouseEventKind::VertWheel(lines) = event.kind {
            let per_tab = self.config.tab_bar_side_lines.max(1) as isize;
            let tabs = (lines.unsigned_abs() as isize / per_tab).max(1);
            self.scroll_side_bar(if lines > 0 { -tabs } else { tabs });
        }
        true
    }

    /// The column itself, under its tabs, and the inner edge that resizes it.
    pub(super) fn side_bar_ui_items(&self, bar: SideBarArea) -> (UIItem, UIItem) {
        let grab = (EDGE_GRAB_POINTS * self.dimensions.dpi as f32 / 72.).max(2.);
        let edge = if self.config.tab_bar_position() == TabBarPosition::Right {
            bar.x
        } else {
            bar.x + bar.width
        };
        let item = |x: f32, width: f32, item_type| UIItem {
            x: x.max(0.) as usize,
            y: bar.top as usize,
            width: width as usize,
            height: (bar.bottom - bar.top).max(0.) as usize,
            item_type,
        };
        (
            item(
                bar.x,
                bar.width,
                UIItemType::TabBar(crate::tabbar::TabBarItem::None),
            ),
            item(edge - grab, grab * 2., UIItemType::SideBarEdge),
        )
    }

    pub(super) fn mouse_event_side_bar_edge(
        &mut self,
        item: UIItem,
        event: MouseEvent,
        context: &dyn WindowOps,
    ) {
        if matches!(event.kind, MouseEventKind::Press(MousePress::Left)) {
            // A press beside the title bar was taken for a window drag.
            self.window_drag.is_window_dragging = false;
            self.window_drag.position = None;
            self.tab_drag_state = None;
            self.dragging.replace((item, event));
        }
        context.set_cursor(Some(MouseCursor::SizeLeftRight));
    }

    pub(super) fn drag_side_bar_edge(
        &mut self,
        item: UIItem,
        start_event: MouseEvent,
        event: MouseEvent,
        context: &dyn WindowOps,
    ) {
        context.set_cursor(Some(MouseCursor::SizeLeftRight));
        self.dragging.replace((item, start_event));
        let Some(bar) = self.side_bar_area() else {
            return;
        };
        let pointer = event.coords.x as f32;
        let width = if self.config.tab_bar_position() == TabBarPosition::Right {
            bar.x + bar.width - pointer
        } else {
            pointer - bar.x
        };
        let cell_width = self.render_metrics.cell_size.width.max(1) as f32;
        let cols = side_bar_cols(
            (width / cell_width).round().max(0.) as usize,
            self.window_cols(),
        );
        if cols == (bar.width / cell_width).round() as usize {
            return;
        }
        self.side_bar.drag_cols = Some(cols);
        let Some(window) = self.window.clone() else {
            return;
        };
        // Like a live window resize: panes reflow now, and their programs hear
        // about the new size once, on release.
        let live = std::mem::replace(&mut self.resize_state.live_resizing, true);
        let dimensions = self.dimensions;
        self.apply_dimensions(&dimensions, None, &window, false);
        self.resize_state.live_resizing = live;
        self.update_title_impl();
        context.invalidate();
    }

    /// On release: keep the new width, for every window and the next start.
    pub(super) fn finish_side_bar_drag(&mut self) {
        let Some(cols) = self.side_bar.drag_cols else {
            return;
        };
        self.flush_pending_pty_resize();
        self.change_tab_bar(|saved| saved.side_width = Some(cols));
    }

    pub(super) fn forget_side_bar_drag(&mut self) {
        self.side_bar.drag_cols = None;
    }

    /// Remembers a choice about the tab bar and applies it to every window.
    pub(super) fn change_tab_bar(&mut self, change: impl FnOnce(&mut config::SavedTabBar)) {
        match config::update_saved_tab_bar(change) {
            Ok(()) => config::reload(),
            Err(err) => {
                log::error!("cannot save the tab bar choice: {err:#}");
                self.show_toast("Could not save the tab bar choice".to_string());
                self.forget_side_bar_drag();
                if let Some(window) = self.window.clone() {
                    let dimensions = self.dimensions;
                    self.apply_dimensions(&dimensions, None, &window, false);
                    window.invalidate();
                }
            }
        }
    }
}
