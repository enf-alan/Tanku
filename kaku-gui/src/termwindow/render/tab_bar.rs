use crate::quad::TripleLayerQuadAllocator;
use crate::tabbar::TabBarItem;
use crate::termwindow::render::{
    forces_opaque_tanku_tui_window_background, RenderScreenLineParams,
};
use crate::utilsprites::RenderMetrics;
use config::ConfigHandle;
use mux::renderable::RenderableDimensions;
use wezterm_term::color::{ColorAttribute, ColorPalette};
use wezterm_term::{CellAttributes, Line};
use window::color::LinearRgba;

/// Layers for a retro tab drag, above the bar and stationary Touch Mode close
/// buttons (z 1), and below overlays and the agent title (z 30). Each tier
/// leaves the next z-index for that tab's Touch Mode close button.
pub(crate) const SLIDING_TAB_ZINDEX: i8 = 10;
pub(crate) const DRAGGED_TAB_ZINDEX: i8 = 12;

impl crate::TermWindow {
    /// Top edge of a top or bottom tab bar. Also valid while the bar is hidden, so
    /// the keyboard tab rename editor can open where the bar would sit.
    pub fn tab_bar_y(&self, tab_bar_height: f32) -> f32 {
        let border = self.get_os_border();
        if self.config.tab_bar_at_bottom {
            ((self.dimensions.pixel_height as f32) - tab_bar_height - border.bottom.get() as f32)
                .max(0.)
        } else {
            // Offset below the OS top inset so cells aren't clipped by the
            // macOS rounded corner / integrated buttons window mask.
            border.top.get() as f32
        }
    }

    pub fn paint_tab_bar(&mut self, layers: &mut TripleLayerQuadAllocator) -> anyhow::Result<()> {
        let tab_bar_height = self.tab_bar_pixel_height()?;
        let tab_bar_y = self.tab_bar_y(tab_bar_height);
        let side_bar = self.side_bar_area();
        let panes = self.get_panes_to_render();
        let force_opaque_tab_bar_background = forces_opaque_tanku_tui_window_background(&panes);

        if self.config.use_fancy_tab_bar {
            if self.fancy_tab_bar.is_none() {
                let palette = self.palette().clone();
                let tab_bar = self.build_fancy_tab_bar(&palette)?;
                self.fancy_tab_bar.replace(tab_bar);
            }

            // In transparent mode, fill the tab bar area with a transparent
            // background so it blends consistently with the window.
            let window_is_transparent =
                !self.window_background.is_empty() || self.config.window_background_opacity != 1.0;
            if window_is_transparent && !force_opaque_tab_bar_background {
                let tab_bar_bg = if let Some(active) = self.get_active_pane_or_overlay() {
                    active
                        .palette()
                        .background
                        .to_linear()
                        .mul_alpha(self.config.window_background_opacity)
                } else {
                    self.palette()
                        .background
                        .to_linear()
                        .mul_alpha(self.config.window_background_opacity)
                };
                self.filled_rectangle(
                    layers,
                    0,
                    euclid::rect(
                        0.0,
                        tab_bar_y,
                        self.dimensions.pixel_width as f32,
                        tab_bar_height,
                    ),
                    tab_bar_bg,
                )?;
            }

            let mut fancy_ui_items = self.paint_fancy_tab_bar()?;
            self.ui_items.append(&mut fancy_ui_items);
            return Ok(());
        }

        let palette = self.palette().clone();

        // A tab drag draws the dragged tab, and the neighbors sliding out of
        // its way, at pixel offsets: the bar itself is a row of cells.
        self.cleanup_tab_animations();
        let tab_offsets = self.compute_tab_render_offsets();
        let dragged_idx = self
            .tab_drag_state
            .as_ref()
            .filter(|state| state.has_dragged)
            .map(|state| state.tab_idx);

        // A terminal row with line_height, top or bottom: titles sit centered
        // with room around them, and top tabs don't clip against the macOS
        // titlebar mask. The rename field sizes itself from this row (#382).
        let tab_metrics = self.render_metrics;
        let cell_width = tab_metrics.cell_size.width as f32;
        let cell_height = tab_metrics.cell_size.height as f32;

        // Where the bar's first cell is drawn.
        let (bar_left, bar_top) = match side_bar {
            Some(bar) => (bar.x, bar.list_top),
            None => (0., tab_bar_y),
        };
        let side_items = side_bar.map(|bar| self.side_bar_ui_items(bar));
        if let Some((column, _)) = &side_items {
            self.ui_items.push(column.clone());
        }
        self.ui_items.append(&mut self.tab_bar.compute_ui_items(
            bar_left as usize,
            bar_top as usize,
            tab_metrics.cell_size.height as usize,
            tab_metrics.cell_size.width as usize,
        ));
        if let Some((_, edge)) = side_items {
            self.ui_items.push(edge);
        }

        let window_is_transparent =
            !self.window_background.is_empty() || self.config.window_background_opacity != 1.0;
        let effective_window_is_transparent =
            window_is_transparent && !force_opaque_tab_bar_background;
        let gl_state = self.render_state.as_ref().unwrap();
        let white_space = gl_state.util_sprites.white_space.texture_coords();
        let filled_box = gl_state.util_sprites.filled_box.texture_coords();
        let default_bg = palette
            .resolve_bg(ColorAttribute::Default)
            .to_linear()
            .mul_alpha(if effective_window_is_transparent {
                0.
            } else {
                self.config.text_background_opacity
            });
        let tab_bar_bg = if let Some(active) = self.get_active_pane_or_overlay() {
            active
                .palette()
                .background
                .to_linear()
                .mul_alpha(self.config.window_background_opacity)
        } else {
            palette
                .background
                .to_linear()
                .mul_alpha(self.config.window_background_opacity)
        };

        let bar_rect = match side_bar {
            Some(bar) => euclid::rect(bar.x, bar.top, bar.width, (bar.bottom - bar.top).max(0.)),
            None => euclid::rect(
                0.0,
                tab_bar_y,
                self.dimensions.pixel_width as f32,
                tab_bar_height,
            ),
        };
        if effective_window_is_transparent {
            self.filled_rectangle(layers, 0, bar_rect, tab_bar_bg)?;
        }

        let cursor = Default::default();
        let draw_line = |line: &Line,
                         top_pixel_y: f32,
                         left_pixel_x: f32,
                         pixel_width: f32,
                         cols: usize,
                         layers: &mut TripleLayerQuadAllocator|
         -> anyhow::Result<()> {
            let dims = RenderableDimensions {
                cols,
                physical_top: 0,
                scrollback_rows: 0,
                scrollback_top: 0,
                viewport_rows: 1,
                dpi: self.terminal_size.dpi,
                pixel_height: tab_metrics.cell_size.height as usize,
                pixel_width: self.terminal_size.pixel_width,
                reverse_video: false,
            };
            let params = RenderScreenLineParams {
                top_pixel_y,
                left_pixel_x,
                pixel_width,
                stable_line_idx: None,
                line,
                selection: 0..0,
                cursor: &cursor,
                palette: &palette,
                dims: &dims,
                config: &self.config,
                cursor_border_color: LinearRgba::default(),
                foreground: palette.foreground.to_linear(),
                pane: None,
                is_active: true,
                selection_fg: LinearRgba::default(),
                selection_bg: LinearRgba::default(),
                cursor_fg: LinearRgba::default(),
                cursor_bg: LinearRgba::default(),
                cursor_is_default_color: true,
                white_space,
                filled_box,
                window_is_transparent: effective_window_is_transparent,
                default_bg,
                style: None,
                font: None,
                use_pixel_positioning: self.config.experimental_pixel_positioning,
                render_metrics: tab_metrics,
                shape_key: None,
                password_input: false,
            };
            self.render_screen_line(params, layers)?;
            Ok(())
        };

        if side_bar.is_some() {
            // Cell backgrounds are drawn as render_screen_line does.
            let cell_bg = |attrs: &CellAttributes| {
                palette
                    .resolve_bg(attrs.background())
                    .to_linear()
                    .mul_alpha(self.config.text_background_opacity)
            };
            self.filled_rectangle(layers, 0, bar_rect, cell_bg(self.tab_bar.background()))?;

            // Entries at rest first, then sliding neighbors, and the dragged
            // tab last on its own layer, so it covers whatever it passes over.
            for entry in self.tab_bar.entries() {
                let Some(fill) = &entry.fill else {
                    continue;
                };
                let tab_idx = match entry.item {
                    TabBarItem::Tab { tab_idx, .. } => Some(tab_idx),
                    _ => None,
                };
                let offset = tab_idx.and_then(|idx| tab_offsets.get(&idx));
                let (dx, dy) = offset.copied().unwrap_or_default();
                let height = entry.rows as f32 * cell_height;
                let rect = euclid::rect(
                    bar_left + dx,
                    bar_top + entry.row as f32 * cell_height + dy,
                    bar_rect.width(),
                    height,
                );
                let draw_entry = |layers: &mut TripleLayerQuadAllocator| -> anyhow::Result<()> {
                    if fill.background() != self.tab_bar.background().background()
                        || offset.is_some()
                    {
                        self.filled_rectangle(layers, 0, rect, cell_bg(fill))?;
                    }
                    let text_height = entry.text.len() as f32 * cell_height;
                    let text_top = rect.min_y() + ((height - text_height) / 2.).max(0.).floor();
                    for (nth, line) in entry.text.iter().enumerate() {
                        draw_line(
                            line,
                            text_top + nth as f32 * cell_height,
                            rect.min_x() + cell_width,
                            line.len() as f32 * cell_width,
                            line.len(),
                            layers,
                        )?;
                    }
                    Ok(())
                };
                if offset.is_none() {
                    draw_entry(layers)?;
                    continue;
                }
                let zindex = if tab_idx == dragged_idx {
                    DRAGGED_TAB_ZINDEX
                } else {
                    SLIDING_TAB_ZINDEX
                };
                let layer = gl_state.layer_for_zindex(zindex)?;
                let mut lifted_layers = layer.quad_allocator();
                if effective_window_is_transparent {
                    self.filled_rectangle(&mut lifted_layers, 0, rect, tab_bar_bg)?;
                }
                draw_entry(&mut lifted_layers)?;
            }
            self.paint_side_bar_trim(layers, &palette)?;
        } else {
            let (base_lines, mut lifted) = if tab_offsets.is_empty() {
                (None, vec![])
            } else {
                let (base, lifted) = self
                    .tab_bar
                    .lift_tabs(|tab_idx| tab_offsets.contains_key(&tab_idx));
                (Some(base), lifted)
            };
            let bar_cols = self.dimensions.pixel_width / tab_metrics.cell_size.width as usize;
            let rows = base_lines.as_deref().unwrap_or(self.tab_bar.lines());
            // While a row is being added or taken away the bar still has the
            // old number of lines; never draw past its height.
            for (row, line) in rows.iter().take(self.tab_bar_rows).enumerate() {
                draw_line(
                    line,
                    tab_bar_y + row as f32 * cell_height,
                    0.,
                    self.dimensions.pixel_width as f32,
                    bar_cols,
                    layers,
                )?;
            }

            // Neighbors slide above the bar, and the dragged tab is drawn last on
            // its own layer, so it covers whatever it passes over.
            lifted.sort_by_key(|tab| Some(tab.tab_idx) == dragged_idx);
            for tab in &lifted {
                let zindex = if Some(tab.tab_idx) == dragged_idx {
                    DRAGGED_TAB_ZINDEX
                } else {
                    SLIDING_TAB_ZINDEX
                };
                let layer = gl_state.layer_for_zindex(zindex)?;
                let mut lifted_layers = layer.quad_allocator();
                let (dx, dy) = tab_offsets[&tab.tab_idx];
                let left = tab.x as f32 * cell_width + dx;
                let top = tab_bar_y + tab.row as f32 * cell_height + dy;
                let width = tab.line.len() as f32 * cell_width;
                if effective_window_is_transparent {
                    // Tab cells sit on the window background here, so give the
                    // lifted tab the bar's own fill to hide what it passes over.
                    self.filled_rectangle(
                        &mut lifted_layers,
                        0,
                        euclid::rect(left, top, width, cell_height),
                        tab_bar_bg,
                    )?;
                }
                draw_line(
                    &tab.line,
                    top,
                    left,
                    width,
                    tab.line.len(),
                    &mut lifted_layers,
                )?;
            }
        }

        if self.touch_mode {
            self.paint_tab_close_buttons(bar_left, bar_top, &tab_offsets, dragged_idx)?;
        }
        Ok(())
    }

    /// The line between a side bar and the terminal, and a scroll mark beside
    /// it while the list has more tabs than fit.
    fn paint_side_bar_trim(
        &self,
        layers: &mut TripleLayerQuadAllocator,
        palette: &ColorPalette,
    ) -> anyhow::Result<()> {
        let Some(bar) = self.side_bar_area() else {
            return Ok(());
        };
        let points = |n: f32| (n * self.dimensions.dpi as f32 / 72.).round().max(1.);
        let line = points(0.5);
        let on_right = self.config.tab_bar_position() == config::TabBarPosition::Right;
        // Distance from the inner edge into the bar.
        let inside = |offset: f32, width: f32| {
            if on_right {
                bar.x + offset
            } else {
                bar.x + bar.width - offset - width
            }
        };
        self.filled_rectangle(
            layers,
            2,
            euclid::rect(inside(0., line), bar.top, line, bar.bottom - bar.top),
            palette.split.to_linear(),
        )?;
        if let Some(side) = self.tab_bar.side().filter(|side| side.overflows()) {
            let list =
                (side.visible * side.lines) as f32 * self.render_metrics.cell_size.height as f32;
            let width = points(2.);
            let per_tab = list / side.total as f32;
            self.filled_rectangle(
                layers,
                2,
                euclid::rect(
                    inside(line + points(1.), width),
                    bar.list_top + side.first as f32 * per_tab,
                    width,
                    side.visible as f32 * per_tab,
                ),
                palette.foreground.to_linear().mul_alpha(0.35),
            )?;
        }
        Ok(())
    }

    /// Height a top or bottom bar takes for `rows` rows of tabs. A side bar
    /// takes width instead.
    pub fn tab_bar_pixel_height_impl(
        config: &ConfigHandle,
        fontconfig: &wezterm_font::FontConfiguration,
        render_metrics: &RenderMetrics,
        rows: usize,
    ) -> anyhow::Result<f32> {
        if config.tab_bar_position().is_side() {
            Ok(0.)
        } else if config.use_fancy_tab_bar {
            let font = fontconfig.title_font()?;
            Ok((font.metrics().cell_height.get() as f32 * 1.75).ceil())
        } else {
            // Terminal rows, line_height included, at the top or bottom:
            // the compact natural height read as cramped at the bottom.
            Ok(render_metrics.cell_size.height as f32 * rows as f32)
        }
    }

    /// Cheap approximation of tab bar height that avoids the ~485ms cost of
    /// resolving the title font on macOS cold start (CoreText substitution
    /// lookup + HarfBuzz shaper init). Used only to compute initial window
    /// dimensions; the real height is computed lazily on first render via
    /// `tab_bar_pixel_height()`.
    pub fn estimated_tab_bar_pixel_height(
        config: &ConfigHandle,
        render_metrics: &RenderMetrics,
        rows: usize,
    ) -> f32 {
        if config.tab_bar_position().is_side() {
            0.
        } else if config.use_fancy_tab_bar {
            // Mirror tab_bar_pixel_height_impl's fancy-path formula, but use
            // the terminal cell height as a stand-in for the title font cell
            // height. The two differ by ~1-2 pixels in typical configs.
            (render_metrics.cell_size.height as f32 * 1.75).ceil()
        } else {
            render_metrics.cell_size.height as f32 * rows as f32
        }
    }

    pub fn tab_bar_pixel_height(&self) -> anyhow::Result<f32> {
        Self::tab_bar_pixel_height_impl(
            &self.config,
            &self.fonts,
            &self.render_metrics,
            self.tab_bar_rows,
        )
    }
}
