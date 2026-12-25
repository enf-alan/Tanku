//! Where the tab bar sits and how big it is: the config keys' types, and the
//! choice made in the app, which is remembered in `tab_bar.json` beside the
//! user's config and wins over the config file until it is reset.

use crate::config::Config;
use anyhow::Context;
use std::path::{Path, PathBuf};
use wezterm_dynamic::{FromDynamic, ToDynamic};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, FromDynamic, ToDynamic)]
pub enum TabBarPosition {
    #[default]
    Bottom,
    Top,
    Left,
    Right,
}

impl TabBarPosition {
    pub const ALL: [Self; 4] = [Self::Bottom, Self::Top, Self::Left, Self::Right];

    pub fn is_side(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Bottom => "Bottom",
            Self::Top => "Top",
            Self::Left => "Left",
            Self::Right => "Right",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|p| p.name() == name)
    }
}

/// Most rows a top or bottom bar wraps over, and most lines a side tab has.
pub const TAB_BAR_MAX_ROWS: usize = 3;
/// Narrowest side bar, in cells. The widest is half the window, which only
/// the window knows, so `tab_bar_side_width` has no upper clamp here.
pub const TAB_BAR_MIN_SIDE_WIDTH: usize = 12;
pub(crate) const TAB_BAR_DEFAULT_SIDE_WIDTH: usize = 24;

/// The choice made in the app. A field that was never chosen follows the
/// config file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SavedTabBar {
    pub position: Option<TabBarPosition>,
    pub rows: Option<usize>,
    pub side_width: Option<usize>,
    pub side_lines: Option<usize>,
}

impl SavedTabBar {
    /// Reads each field on its own, so one bad value does not lose the rest.
    fn parse(text: &str) -> Self {
        let value: serde_json::Value = match serde_json::from_str(text) {
            Ok(value) => value,
            Err(err) => {
                log::warn!("ignoring unreadable tab_bar.json: {err:#}");
                return Self::default();
            }
        };
        let number = |key: &str| value.get(key)?.as_u64().map(|n| n as usize);
        Self {
            position: value
                .get("position")
                .and_then(|v| v.as_str())
                .and_then(TabBarPosition::from_name),
            rows: number("rows"),
            side_width: number("side_width"),
            side_lines: number("side_lines"),
        }
    }

    fn to_json(&self) -> String {
        let mut map = serde_json::Map::new();
        if let Some(position) = self.position {
            map.insert("position".into(), position.name().into());
        }
        for (key, value) in [
            ("rows", self.rows),
            ("side_width", self.side_width),
            ("side_lines", self.side_lines),
        ] {
            if let Some(value) = value {
                map.insert(key.into(), value.into());
            }
        }
        format!("{:#}\n", serde_json::Value::Object(map))
    }

    pub(crate) fn load_from(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(err) => {
                if err.kind() != std::io::ErrorKind::NotFound {
                    log::warn!("cannot read {}: {err:#}", path.display());
                }
                Self::default()
            }
        }
    }

    fn save_to(&self, path: &Path) -> anyhow::Result<()> {
        if *self == Self::default() {
            return match std::fs::remove_file(path) {
                Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                    Err(err).with_context(|| format!("remove {}", path.display()))
                }
                _ => Ok(()),
            };
        }
        if let Some(dir) = path.parent() {
            crate::create_user_owned_dirs(dir)
                .with_context(|| format!("create {}", dir.display()))?;
        }
        crate::write_new_file_atomic(path, self.to_json().as_bytes())
    }
}

/// The remembered choice lives beside the user's config.
pub fn saved_tab_bar_path() -> PathBuf {
    crate::CONFIG_DIRS
        .first()
        .cloned()
        .unwrap_or_else(|| crate::HOME_DIR.join(".config").join("tanku"))
        .join("tab_bar.json")
}

/// Changes the remembered choice. The caller reloads the config, which
/// applies it to every window. `SavedTabBar::default()` forgets it.
pub fn update_saved_tab_bar(change: impl FnOnce(&mut SavedTabBar)) -> anyhow::Result<()> {
    let path = saved_tab_bar_path();
    let mut saved = SavedTabBar::load_from(&path);
    change(&mut saved);
    saved.save_to(&path)
}

impl Config {
    /// Settles the tab bar keys: the remembered choice, then the config file,
    /// then the default, clamped. Afterwards `tab_bar_position` is always set
    /// and `tab_bar_at_bottom` means "not at the top", which is what the code
    /// that only cares about the title bar strip asks.
    pub(crate) fn resolve_tab_bar(&mut self, saved: &SavedTabBar) {
        let position =
            saved
                .position
                .or(self.tab_bar_position)
                .unwrap_or(if self.tab_bar_at_bottom {
                    TabBarPosition::Bottom
                } else {
                    TabBarPosition::Top
                });
        self.tab_bar_position = Some(position);
        self.tab_bar_at_bottom = position != TabBarPosition::Top;
        self.tab_bar_rows = saved
            .rows
            .unwrap_or(self.tab_bar_rows)
            .clamp(1, TAB_BAR_MAX_ROWS);
        self.tab_bar_side_lines = saved
            .side_lines
            .unwrap_or(self.tab_bar_side_lines)
            .clamp(1, TAB_BAR_MAX_ROWS);
        self.tab_bar_side_width = saved
            .side_width
            .unwrap_or(self.tab_bar_side_width)
            .max(TAB_BAR_MIN_SIDE_WIDTH);
        // The fancy bar lays out a single row only.
        if position.is_side() || self.tab_bar_rows > 1 {
            self.use_fancy_tab_bar = false;
        }
    }

    pub fn tab_bar_position(&self) -> TabBarPosition {
        self.tab_bar_position.unwrap_or(if self.tab_bar_at_bottom {
            TabBarPosition::Bottom
        } else {
            TabBarPosition::Top
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_choice_survives_a_round_trip_and_a_reset() {
        let dir = std::env::temp_dir().join(format!("tanku-tab-bar-{}", std::process::id()));
        let path = dir.join("made-on-save").join("tab_bar.json");
        assert_eq!(SavedTabBar::load_from(&path), SavedTabBar::default());
        let saved = SavedTabBar {
            position: Some(TabBarPosition::Left),
            rows: None,
            side_width: Some(31),
            side_lines: Some(2),
        };
        saved.save_to(&path).unwrap();
        assert_eq!(SavedTabBar::load_from(&path), saved);
        SavedTabBar::default().save_to(&path).unwrap();
        assert!(!path.exists());
        SavedTabBar::default().save_to(&path).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_broken_file_falls_back_and_a_bad_field_loses_only_itself() {
        assert_eq!(SavedTabBar::parse("{ not json"), SavedTabBar::default());
        assert_eq!(SavedTabBar::parse("[1, 2]"), SavedTabBar::default());
        assert_eq!(
            SavedTabBar::parse(r#"{"position": "Middle", "rows": -2, "side_width": 30, "x": 1}"#),
            SavedTabBar {
                side_width: Some(30),
                ..Default::default()
            }
        );
    }

    #[test]
    fn numbers_out_of_range_are_clamped() {
        let mut config = Config::default();
        config.resolve_tab_bar(&SavedTabBar {
            position: None,
            rows: Some(9),
            side_width: Some(0),
            side_lines: Some(0),
        });
        assert_eq!(config.tab_bar_rows, 3);
        assert_eq!(config.tab_bar_side_width, TAB_BAR_MIN_SIDE_WIDTH);
        assert_eq!(config.tab_bar_side_lines, 1);
    }

    #[test]
    fn the_remembered_choice_wins_over_the_config_file_and_old_key() {
        let mut config = Config::default();
        config.tab_bar_at_bottom = true;
        config.resolve_tab_bar(&SavedTabBar::default());
        assert_eq!(config.tab_bar_position(), TabBarPosition::Bottom);

        let mut config = Config::default();
        config.tab_bar_at_bottom = true;
        config.tab_bar_position = Some(TabBarPosition::Top);
        config.resolve_tab_bar(&SavedTabBar::default());
        assert_eq!(config.tab_bar_position(), TabBarPosition::Top);
        assert!(!config.tab_bar_at_bottom);
        assert!(config.use_fancy_tab_bar);

        let mut config = Config::default();
        config.tab_bar_position = Some(TabBarPosition::Top);
        config.resolve_tab_bar(&SavedTabBar {
            position: Some(TabBarPosition::Right),
            ..Default::default()
        });
        assert_eq!(config.tab_bar_position(), TabBarPosition::Right);
        assert!(config.tab_bar_at_bottom, "a side bar is not at the top");
        assert!(!config.use_fancy_tab_bar);
    }
}
