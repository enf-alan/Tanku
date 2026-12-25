use crate::tab_layout::{wrap_tabs, SideLayout, TabBarSpec};
use crate::termwindow::{PaneInformation, TabInformation, UIItem, UIItemType};
use config::{ConfigHandle, TabBarColors};
use finl_unicode::grapheme_clusters::Graphemes;
use mlua::FromLua;
use mux::pane::{CachePolicy, Pane};
use mux::tab::TabId;
use mux::Mux;
use std::path::Path;
use termwiz::cell::{unicode_column_width, Cell, CellAttributes};
use termwiz::color::{ColorAttribute, ColorSpec};
use termwiz::escape::csi::Sgr;
use termwiz::escape::parser::Parser;
use termwiz::escape::{Action, ControlCode, CSI};
use termwiz::surface::SEQ_ZERO;
use termwiz_funcs::{format_as_escapes, FormatColor, FormatItem};
use wezterm_term::{Line, Progress};
use window::{IntegratedTitleButton, IntegratedTitleButtonAlignment, IntegratedTitleButtonStyle};

#[derive(Clone, Debug, PartialEq)]
pub struct TabBarState {
    /// The rows of a top or bottom bar. A side bar draws its entries' `text`
    /// instead and leaves this empty.
    lines: Vec<Line>,
    items: Vec<TabEntry>,
    /// Touch Mode close buttons, drawn over blank cells kept at the end of
    /// each tab.
    close_slots: Vec<CloseSlot>,
    /// The bar's own background, which fills the cells a dragged tab leaves.
    background: CellAttributes,
    /// Which tabs a side bar shows.
    side: Option<SideLayout>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloseSlot {
    pub tab_idx: usize,
    pub active: bool,
    /// First cell, cells, first row and rows of the slot.
    pub x: usize,
    pub width: usize,
    pub row: usize,
    pub rows: usize,
}

/// A tab taken out of a top or bottom bar to be drawn at a pixel offset.
pub struct LiftedTab {
    pub tab_idx: usize,
    pub x: usize,
    pub row: usize,
    pub line: Line,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabBarItem {
    None,
    LeftStatus,
    RightStatus,
    Tab { tab_idx: usize, active: bool },
    NewTabButton,
    WindowButton(IntegratedTitleButton),
}

#[derive(Clone, Debug, PartialEq)]
pub struct TabEntry {
    pub item: TabBarItem,
    pub title: Line,
    pub progress: Progress,
    pub x: usize,
    pub width: usize,
    /// First row and rows of the entry within the bar.
    pub row: usize,
    pub rows: usize,
    /// What a side bar draws: the wrapped title, over the entry's own colors.
    pub text: Vec<Line>,
    pub fill: Option<CellAttributes>,
}

impl TabEntry {
    /// An entry on one row of a top or bottom bar.
    fn in_row(
        item: TabBarItem,
        title: Line,
        progress: Progress,
        x: usize,
        width: usize,
        row: usize,
    ) -> Self {
        Self {
            item,
            title,
            progress,
            x,
            width,
            row,
            rows: 1,
            text: vec![],
            fill: None,
        }
    }
}

#[derive(Clone, Debug)]
struct TitleText {
    items: Vec<FormatItem>,
}

/// The visible text of a tab title, without colors or attributes.
#[cfg(feature = "remote")]
fn title_plain_text(title: &TitleText) -> String {
    title
        .items
        .iter()
        .filter_map(|item| match item {
            FormatItem::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

#[derive(Clone, Debug)]
struct BatchTabTitles {
    callback_present: bool,
    titles: Vec<Option<TitleText>>,
}

impl BatchTabTitles {
    fn without_callback(count: usize) -> Self {
        Self {
            callback_present: false,
            titles: vec![None; count],
        }
    }
}

fn parse_format_tab_title_result<'lua>(
    v: mlua::Value<'lua>,
    lua: &'lua mlua::Lua,
) -> mlua::Result<Option<TitleText>> {
    match &v {
        mlua::Value::Nil => Ok(None),
        mlua::Value::Table(_) => {
            let items = <Vec<FormatItem>>::from_lua(v, lua)?;
            // Validate table payload from Lua early so downstream
            // format_as_escapes(...).expect() stays infallible.
            let _ = format_as_escapes(items.clone()).map_err(mlua::Error::external)?;
            Ok(Some(TitleText { items }))
        }
        _ => {
            let s = String::from_lua(v, lua)?;
            Ok(Some(TitleText {
                items: vec![FormatItem::Text(s)],
            }))
        }
    }
}

fn has_format_tab_title_callback(lua: &mlua::Lua) -> mlua::Result<bool> {
    let tbl: mlua::Value = lua.named_registry_value("wezterm-event-format-tab-title")?;
    Ok(matches!(tbl, mlua::Value::Table(_)))
}

/// The title a fresh terminal reports before any program sets one through
/// OSC 0/2 (`term/src/terminalstate/mod.rs`). It is a placeholder, not a title
/// an application chose, so `tab_title_use_pane_title` must fall through it.
pub(crate) const DEFAULT_PANE_TITLE: &str = "tanku";

/// The pane title an application set through OSC 0/2, when the user opted into
/// showing it with `tab_title_use_pane_title`.
fn app_pane_title<'a>(config: &ConfigHandle, pane: &'a PaneInformation) -> Option<&'a str> {
    (config.tab_title_use_pane_title && !pane.title.is_empty() && pane.title != DEFAULT_PANE_TITLE)
        .then_some(pane.title.as_str())
}

fn ssh_destination_for_default_title(
    tab: &TabInformation,
    config: &ConfigHandle,
) -> Option<String> {
    let pane = tab.active_pane.as_ref()?;
    if tab.tab_title.is_empty() && app_pane_title(config, pane).is_none() {
        ssh_destination_for_pane(pane)
    } else {
        None
    }
}

fn call_format_tab_titles_batch_with_lua(
    lua: &mlua::Lua,
    tab_info: &[TabInformation],
    pane_info: &[PaneInformation],
    config: &ConfigHandle,
    tab_max_width: usize,
) -> mlua::Result<BatchTabTitles> {
    let n = tab_info.len();
    if !has_format_tab_title_callback(lua)? {
        return Ok(BatchTabTitles::without_callback(n));
    }

    // Serialize shared data once for all tabs.
    let tabs = lua.create_sequence_from(tab_info.iter().cloned())?;
    let panes = lua.create_sequence_from(pane_info.iter().cloned())?;
    let lua_config = luahelper::to_lua(lua, (**config).clone())?;

    let mut results = Vec::with_capacity(n);
    for tab in tab_info {
        // Default SSH titles skip Lua unless pane titles are enabled.
        if ssh_destination_for_default_title(tab, config).is_some() {
            results.push(None);
            continue;
        }

        let result = config::lua::emit_sync_callback(
            lua,
            (
                "format-tab-title".to_string(),
                (
                    tab.clone(),
                    tabs.clone(),
                    panes.clone(),
                    lua_config.clone(),
                    false,
                    tab_max_width,
                ),
            ),
        )
        .and_then(|v| parse_format_tab_title_result(v, lua));
        match result {
            Ok(title) => results.push(title),
            Err(err) => {
                log::warn!("format-tab-title: {}", err);
                results.push(None);
            }
        }
    }

    Ok(BatchTabTitles {
        callback_present: true,
        titles: results,
    })
}

/// Calls format-tab-title for all tabs in a single Lua scope, serializing
/// Config, tabs, and panes sequences only once instead of once per tab.
/// Returns None for default SSH titles or when no callback is registered.
fn call_format_tab_titles_batch(
    tab_info: &[TabInformation],
    pane_info: &[PaneInformation],
    config: &ConfigHandle,
    tab_max_width: usize,
) -> BatchTabTitles {
    let n = tab_info.len();
    match config::run_immediate_with_lua_config(|lua| {
        let Some(lua) = lua else {
            return Ok(BatchTabTitles::without_callback(n));
        };
        Ok(call_format_tab_titles_batch_with_lua(
            &lua,
            tab_info,
            pane_info,
            config,
            tab_max_width,
        )?)
    }) {
        Ok(v) => v,
        Err(err) => {
            log::warn!("format-tab-title (batch): {}", err);
            BatchTabTitles::without_callback(n)
        }
    }
}

/// Calls format-tab-title for a single tab with hover=true.
/// Only invoked when the mouse is actually over a non-active tab and a
/// format-tab-title callback is registered.
fn call_format_tab_title_hover_with_lua(
    lua: &mlua::Lua,
    tab: &TabInformation,
    tab_info: &[TabInformation],
    pane_info: &[PaneInformation],
    config: &ConfigHandle,
    tab_max_width: usize,
) -> mlua::Result<Option<TitleText>> {
    let tabs = lua.create_sequence_from(tab_info.iter().cloned())?;
    let panes = lua.create_sequence_from(pane_info.iter().cloned())?;
    let v = config::lua::emit_sync_callback(
        lua,
        (
            "format-tab-title".to_string(),
            (
                tab.clone(),
                tabs,
                panes,
                (**config).clone(),
                true,
                tab_max_width,
            ),
        ),
    )?;
    parse_format_tab_title_result(v, lua)
}

fn call_format_tab_title_hover(
    tab: &TabInformation,
    tab_info: &[TabInformation],
    pane_info: &[PaneInformation],
    config: &ConfigHandle,
    tab_max_width: usize,
) -> Option<TitleText> {
    match config::run_immediate_with_lua_config(|lua| {
        let Some(lua) = lua else {
            return Ok(None);
        };
        Ok(call_format_tab_title_hover_with_lua(
            &lua,
            tab,
            tab_info,
            pane_info,
            config,
            tab_max_width,
        )?)
    }) {
        Ok(s) => s,
        Err(err) => {
            log::warn!("format-tab-title (hover): {}", err);
            None
        }
    }
}

const CONTEXT_PROCESS_SEPARATOR: &str = "\u{00b7}";
const MULTI_PANE_TITLE_SEPARATOR: &str = "\u{2219}";

fn path_title_from_str(path: &str) -> Option<String> {
    let path_str = path.trim_end_matches('/');
    if path_str.is_empty() {
        return None;
    }

    let path = Path::new(path_str);
    let current = path
        .file_name()
        .and_then(|n| n.to_str())
        .or_else(|| path.to_str())?;
    let parent = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("");

    if parent.is_empty() {
        Some(current.to_string())
    } else {
        Some(format!("{parent}/{current}"))
    }
}

fn context_process_title(context: Option<&str>, process: Option<&str>) -> Option<String> {
    let context = context.filter(|s| !s.is_empty());
    let process = process.filter(|s| !s.is_empty());

    match (context, process) {
        (Some(context), Some(process)) if context == process => Some(context.to_string()),
        (Some(context), Some(process)) => {
            Some(format!("{context}{CONTEXT_PROCESS_SEPARATOR}{process}"))
        }
        (Some(context), None) => Some(context.to_string()),
        (None, Some(process)) => Some(process.to_string()),
        (None, None) => None,
    }
}

fn tab_multi_pane_title(tab_id: TabId, include_foreground_process: bool) -> Option<String> {
    let mux = Mux::try_get()?;
    let tab = mux.get_tab(tab_id)?;
    let panes = tab.iter_panes();
    if panes.len() <= 1 {
        return None;
    }
    let mut parts: Vec<String> = Vec::new();
    for pos in panes.iter() {
        let Some(real_pane) = mux.get_pane(pos.pane.pane_id()) else {
            continue;
        };
        // A remote pane's cwd path is on the other host; the host name is the
        // useful context there, not the path or the local `ssh` process.
        let segment = if let Some(host) = ssh_destination_for_real_pane(&real_pane) {
            ssh_title(&host)
        } else {
            let process_title = if include_foreground_process {
                foreground_process_title(&*real_pane)
            } else {
                None
            };
            let path_title = real_pane
                .get_current_working_dir(CachePolicy::AllowStale)
                .and_then(|cwd| path_title_from_str(cwd.path()));
            let Some(segment) =
                context_process_title(path_title.as_deref(), process_title.as_deref())
            else {
                continue;
            };
            segment
        };
        if !parts.iter().any(|p| p == &segment) {
            parts.push(segment);
        }
    }
    if parts.is_empty() {
        return None;
    }
    Some(parts.join(MULTI_PANE_TITLE_SEPARATOR))
}

fn compute_tab_title_from_precomputed(
    tab: &TabInformation,
    config: &ConfigHandle,
    precomputed: Option<TitleText>,
) -> TitleText {
    if let Some(ssh_host) = ssh_destination_for_default_title(tab, config) {
        // This path skips the bundled formatter, so add its `N:` index here.
        let mut title = ssh_title(&ssh_host);
        if config.show_tab_index_in_tab_bar {
            title = format!("{}:{title}", tab_display_index(tab, config));
        }
        return build_default_title(tab, config, &title, false, true);
    }
    match precomputed {
        Some(title) => title,
        None => {
            if let Some(pane) = &tab.active_pane {
                let title = if !tab.tab_title.is_empty() {
                    tab.tab_title.clone()
                } else if let Some(app_title) = app_pane_title(config, pane) {
                    app_title.to_string()
                } else if let Some(multi) =
                    tab_multi_pane_title(tab.tab_id, config.tab_title_show_foreground_process)
                {
                    multi
                } else if let Some(context_title) =
                    pane_context_title(pane, config.tab_title_show_foreground_process)
                {
                    context_title
                } else if let Some(ssh_host) = ssh_destination_for_pane(pane) {
                    ssh_title(&ssh_host)
                } else {
                    pane.title.clone()
                };
                build_default_title(tab, config, &title, true, false)
            } else {
                TitleText {
                    items: vec![FormatItem::Text(" no pane ".to_string())],
                }
            }
        }
    }
}

fn pane_context_title(pane: &PaneInformation, include_foreground_process: bool) -> Option<String> {
    let path_title = pane_cwd_title(pane);
    let process_title = if include_foreground_process {
        foreground_process_title_for_pane_info(pane)
    } else {
        None
    };
    context_process_title(path_title.as_deref(), process_title.as_deref())
}

fn pane_cwd_title(pane: &PaneInformation) -> Option<String> {
    let mux = Mux::try_get()?;
    let real_pane = mux.get_pane(pane.pane_id)?;
    let cwd = real_pane.get_current_working_dir(CachePolicy::AllowStale)?;
    path_title_from_str(cwd.path())
}

pub fn compute_tab_plain_title(tab: &TabInformation) -> String {
    if !tab.tab_title.is_empty() {
        return tab.tab_title.clone();
    }

    if let Some(pane) = &tab.active_pane {
        let config = config::configuration();
        if let Some(app_title) = app_pane_title(&config, pane) {
            return app_title.to_string();
        }
        let include_foreground_process = config.tab_title_show_foreground_process;
        return choose_plain_tab_title(
            ssh_destination_for_pane(pane),
            tab_multi_pane_title(tab.tab_id, include_foreground_process),
            compute_pane_plain_title(pane, include_foreground_process),
        );
    }

    "no pane".to_string()
}

fn choose_plain_tab_title(
    ssh_host: Option<String>,
    multi_pane_title: Option<String>,
    active_pane_title: String,
) -> String {
    ssh_host.or(multi_pane_title).unwrap_or(active_pane_title)
}

pub(crate) fn compute_pane_plain_title(
    pane: &PaneInformation,
    include_foreground_process: bool,
) -> String {
    if let Some(app_title) = app_pane_title(&config::configuration(), pane) {
        return app_title.to_string();
    }
    ssh_destination_for_pane(pane)
        .or_else(|| pane_context_title(pane, include_foreground_process))
        .unwrap_or_else(|| pane.title.clone())
}

fn tab_display_index(tab: &TabInformation, config: &ConfigHandle) -> usize {
    tab.tab_index + usize::from(!config.tab_and_split_indices_are_zero_based)
}

fn build_default_title(
    tab: &TabInformation,
    config: &ConfigHandle,
    title: &str,
    with_tab_index: bool,
    with_edge_padding: bool,
) -> TitleText {
    let mut items = vec![];
    let mut len = 0;
    let mut title = title.to_string();

    let classic_spacing = if config.use_fancy_tab_bar { "" } else { " " };
    if with_tab_index && config.show_tab_index_in_tab_bar {
        let index = format!("{classic_spacing}{}: ", tab_display_index(tab, config));
        len += unicode_column_width(&index, None);
        items.push(FormatItem::Text(index));
        title = format!("{}{classic_spacing}", title);
    }

    if with_edge_padding {
        title = format!(" {} ", title);
    } else if !config.use_fancy_tab_bar {
        while len + unicode_column_width(&title, None) < 5 {
            title.push(' ');
        }
    }

    items.push(FormatItem::Text(title));

    let attention = matches!(tab.progress, Progress::Paused | Progress::Error(_))
        || (config.bell_tab_indicator && tab.has_unread_bell);
    if attention {
        items.push(FormatItem::Foreground(FormatColor::Color(
            "#daae76".to_string(),
        )));
        items.push(FormatItem::Text("\u{2022}".to_string()));
        items.push(FormatItem::Foreground(FormatColor::Default));
    } else {
        items.push(FormatItem::Text(" ".to_string()));
    }

    TitleText { items }
}

/// Nerd Font `md-ssh` glyph (present in the bundled SymbolsNerdFontMono),
/// prefixed to remote host titles so remote tabs read differently from a
/// local directory of the same name.
const SSH_TITLE_GLYPH: char = '\u{f08c0}';

fn ssh_title(host: &str) -> String {
    format!("{} {}", SSH_TITLE_GLYPH, host)
}

/// Detect the SSH destination for a pane, used to show the remote host in tab titles.
///
/// Fallback chain (first match wins):
///   1. `WEZTERM_PROG` user var → parse SSH command
///   2. Domain name prefix (`SSH:` / `SSHMUX:`)
///   3. Foreground process named `ssh` → parse its argv
///   4. CWD host component (e.g. from `file://host/…`)
fn ssh_destination_for_pane(pane: &PaneInformation) -> Option<String> {
    if let Some(command) = pane.user_vars.get("WEZTERM_PROG") {
        if let Some(host) = ssh_target_from_command(command) {
            return Some(host);
        }
    }

    let mux = Mux::try_get()?;
    let real_pane = mux.get_pane(pane.pane_id)?;
    ssh_destination_for_real_pane(&real_pane)
}

/// Same fallback chain as [`ssh_destination_for_pane`], for call sites that
/// hold a mux pane rather than a `PaneInformation` (e.g. per-pane segments in
/// split-tab titles).
fn ssh_destination_for_real_pane(real_pane: &std::sync::Arc<dyn Pane>) -> Option<String> {
    if let Some(command) = real_pane.copy_user_vars().get("WEZTERM_PROG") {
        if let Some(host) = ssh_target_from_command(command) {
            return Some(host);
        }
    }

    let mux = Mux::try_get()?;
    if let Some(domain) = mux.get_domain(real_pane.domain_id()) {
        let name = domain.domain_name();
        if let Some(host) = name
            .strip_prefix("SSH:")
            .or_else(|| name.strip_prefix("SSHMUX:"))
        {
            return Some(host.to_string());
        }
    }

    let fg = real_pane.get_foreground_process_name(CachePolicy::AllowStale)?;
    if !is_remote_shell_command(command_basename(&fg)) {
        return None;
    }

    if let Some(info) = real_pane.get_foreground_process_info(CachePolicy::AllowStale) {
        if let Some(host) = ssh_target_from_tokens(&info.argv) {
            return Some(host);
        }
    }

    real_pane
        .get_current_working_dir(CachePolicy::AllowStale)
        .and_then(|cwd| cwd.host_str().map(ToString::to_string))
}

/// Remote-shell launchers whose first free argument is the destination host.
/// `mosh-client` is excluded on purpose: its argv carries a resolved IP and a
/// key, not the typed host, so it is only detectable via `WEZTERM_PROG`.
fn is_remote_shell_command(basename: &str) -> bool {
    matches!(basename, "ssh" | "mosh" | "autossh" | "et")
}

fn ssh_target_from_command(command: &str) -> Option<String> {
    let tokens = shlex::split(command).unwrap_or_else(|| {
        command
            .split_whitespace()
            .map(ToString::to_string)
            .collect()
    });

    ssh_target_from_tokens(&tokens)
}

fn ssh_target_from_tokens(tokens: &[String]) -> Option<String> {
    if tokens.is_empty() {
        return None;
    }
    let program = command_basename(&tokens[0]);
    if !is_remote_shell_command(program) {
        return None;
    }

    let mut expect_value = false;
    for token in tokens.iter().skip(1) {
        if expect_value {
            expect_value = false;
            continue;
        }
        if token == "--" {
            return None;
        }
        if token.starts_with('-') {
            // autossh's -M (monitor port) takes a value, unlike ssh's -M.
            expect_value = ssh_option_needs_value(token) || (program == "autossh" && token == "-M");
            continue;
        }
        return normalize_ssh_target(token);
    }
    None
}

fn ssh_option_needs_value(token: &str) -> bool {
    if token.len() != 2 || !token.starts_with('-') {
        return false;
    }
    matches!(
        token.chars().nth(1),
        Some(
            'B' | 'b'
                | 'c'
                | 'D'
                | 'E'
                | 'e'
                | 'F'
                | 'I'
                | 'i'
                | 'J'
                | 'L'
                | 'l'
                | 'm'
                | 'O'
                | 'o'
                | 'p'
                | 'Q'
                | 'R'
                | 'S'
                | 'W'
                | 'w'
        )
    )
}

fn command_basename(command: &str) -> &str {
    Path::new(command)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(command)
}

fn normalized_process_basename(command: &str) -> String {
    let mut name = command_basename(command)
        .trim_start_matches('-')
        .to_ascii_lowercase();
    for suffix in [
        "-aarch64-apple-darwin",
        "-arm64-apple-darwin",
        "-x86_64-apple-darwin",
    ] {
        if name.ends_with(suffix) {
            name.truncate(name.len() - suffix.len());
            break;
        }
    }
    name
}

fn is_version_like_process_name(name: &str) -> bool {
    let mut numeric_parts = 0;
    for part in name.split('.') {
        let digit_count = part.bytes().take_while(|b| b.is_ascii_digit()).count();
        if digit_count == 0 {
            return false;
        }
        numeric_parts += 1;
        if numeric_parts < 3 {
            if digit_count != part.len() {
                return false;
            }
            continue;
        }

        let suffix = &part[digit_count..];
        return suffix.is_empty()
            || suffix
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    }
    false
}

fn process_title_from_program(command: &str) -> Option<String> {
    let lowered = command.to_ascii_lowercase();
    let command = normalized_process_basename(command);
    if command.is_empty() || command == "ssh" || is_shell_name(&command) {
        return None;
    }
    if is_version_like_process_name(&command) {
        return if lowered.contains("/claude/versions/") {
            Some("claude".to_string())
        } else {
            None
        };
    }
    Some(command)
}

fn is_shell_name(name: &str) -> bool {
    matches!(
        name,
        "zsh" | "bash" | "fish" | "sh" | "dash" | "ksh" | "tcsh" | "csh"
    )
}

fn process_title_from_argv(argv: &[String]) -> Option<String> {
    let command = argv
        .first()
        .and_then(|arg| process_title_from_program(arg))?;

    if matches!(command.as_str(), "npm" | "pnpm" | "yarn" | "bun") {
        // A foreground process that rewrites its title leaves KERN_PROCARGS2
        // with environment strings where argv entries should be; never join
        // tokens that look like env vars or flags into the title.
        let task: Vec<&str> = argv
            .iter()
            .skip(1)
            .map(|arg| arg.as_str())
            .take_while(|arg| !arg.contains('=') && !arg.starts_with('-'))
            .take(2)
            .collect();
        if !task.is_empty() {
            return Some(format!("{} {}", command, task.join(" ")));
        }
    }

    Some(command)
}

fn process_title_from_user_var(command: &str) -> Option<String> {
    let tokens = shlex::split(command).unwrap_or_else(|| {
        command
            .split_whitespace()
            .map(ToString::to_string)
            .collect()
    });
    process_title_from_argv(&tokens)
}

/// Title for a stateful foreground process ("claude", "vim", "npm run dev").
/// Returns None for idle shells and ssh so path/remote titles keep priority.
///
/// Shell integration keeps WEZTERM_PROG current: the typed command line while
/// one runs, an empty string at an idle prompt. Prefer it over process
/// inspection; it costs no syscalls and names wrapper scripts ("npm run dev")
/// rather than their interpreter ("node").
fn foreground_process_title(pane: &dyn mux::pane::Pane) -> Option<String> {
    if let Some(prog) = pane.copy_user_vars().get("WEZTERM_PROG") {
        return if prog.is_empty() {
            None
        } else {
            process_title_from_user_var(prog)
        };
    }

    if let Some(info) = pane.get_foreground_process_info(CachePolicy::AllowStale) {
        if let Some(title) = process_title_from_argv(&info.argv) {
            return Some(title);
        }
    }

    let proc_name = pane.get_foreground_process_name(CachePolicy::AllowStale)?;
    process_title_from_program(&proc_name)
}

/// Whether the pane's foreground program is an AI agent CLI: its last
/// full-screen view is the conversation, worth keeping across a restart, unlike
/// vim or htop.
pub(crate) fn foreground_is_agent_cli(pane: &dyn mux::pane::Pane) -> bool {
    foreground_agent_cli(pane).is_some()
}

/// The agent and topic the window's top right would show for this tab's
/// active pane, for the browser's tab bar.
#[cfg(feature = "remote")]
fn tab_agent_title(
    tab: &TabInformation,
) -> Option<crate::termwindow::render::agent_title::AgentTitle> {
    let pane = Mux::try_get()?.get_pane(tab.active_pane.as_ref()?.pane_id)?;
    crate::termwindow::render::agent_title::pane_agent_title(&*pane)
}

/// The AI agent CLI running in the pane's foreground, by program name.
pub(crate) fn foreground_agent_cli(pane: &dyn mux::pane::Pane) -> Option<&'static str> {
    let title = foreground_process_title(pane)?;
    match title.split_whitespace().next()? {
        "claude" => Some("claude"),
        "codex" => Some("codex"),
        "kimi" => Some("kimi"),
        "pi" => Some("pi"),
        "agy" => Some("agy"),
        _ => None,
    }
}

fn foreground_process_title_for_pane_info(pane: &PaneInformation) -> Option<String> {
    if let Some(prog) = pane.user_vars.get("WEZTERM_PROG") {
        return if prog.is_empty() {
            None
        } else {
            process_title_from_user_var(prog)
        };
    }
    let mux = Mux::try_get()?;
    let real_pane = mux.get_pane(pane.pane_id)?;
    foreground_process_title(&*real_pane)
}

fn normalize_ssh_target(target: &str) -> Option<String> {
    let mut host = target.trim();
    if host.is_empty() {
        return None;
    }

    if let Some(rest) = host.rsplit_once('@').map(|(_, rhs)| rhs) {
        host = rest;
    }

    if let Some(without_open) = host.strip_prefix('[') {
        if let Some(end) = without_open.find(']') {
            return Some(without_open[..end].to_string());
        }
    }

    if host.matches(':').count() == 1 {
        if let Some((h, port)) = host.rsplit_once(':') {
            if !h.is_empty() && port.chars().all(|c| c.is_ascii_digit()) {
                host = h;
            }
        }
    }

    if host.is_empty() {
        None
    } else {
        Some(host.to_string())
    }
}

fn is_tab_hover(mouse_x: Option<usize>, x: usize, tab_title_len: usize) -> bool {
    mouse_x
        .map(|mouse_x| mouse_x >= x && mouse_x < x + tab_title_len)
        .unwrap_or(false)
}

/// Maximum width, in cell columns, that each tab title may occupy on the
/// non-fancy tab bar. Titles wider than this are truncated, so this is the
/// budget that governs the "tab gets cut off / squeezed to nothing" class of
/// layout bugs. Returns `usize::MAX` when no per-tab cap applies (the fancy
/// bar lays itself out and is never truncated here).
/// Cells kept at the end of each tab for the Touch Mode close button.
const CLOSE_BUTTON_CELLS: usize = 2;
/// Cells a top bar leaves free at its start for the native traffic lights.
const NATIVE_TITLE_BUTTONS_CELLS: usize = 10;

/// Cells the hide, maximize and close buttons that Tanku draws in the tab
/// bar take, at their wider hover form.
fn drawn_title_buttons_cells(config: &ConfigHandle) -> usize {
    let len = |plain: &str, hover: &str| {
        parse_status_text(plain, CellAttributes::default())
            .len()
            .max(parse_status_text(hover, CellAttributes::default()).len())
    };
    let style = &config.tab_bar_style;
    config
        .integrated_title_buttons
        .iter()
        .map(|button| match button {
            IntegratedTitleButton::Hide => len(&style.window_hide, &style.window_hide_hover),
            IntegratedTitleButton::Maximize => {
                len(&style.window_maximize, &style.window_maximize_hover)
            }
            IntegratedTitleButton::Close => len(&style.window_close, &style.window_close_hover),
        })
        .sum()
}

fn tab_width_budget(
    title_width: usize,
    controls_width: usize,
    number_of_tabs: usize,
    tab_max_width: usize,
    use_fancy_tab_bar: bool,
) -> usize {
    let tab_max_width = tab_max_width.max(1);
    if number_of_tabs == 0 {
        tab_max_width
    } else if use_fancy_tab_bar {
        usize::MAX
    } else {
        let available_cells = title_width.saturating_sub(controls_width);
        // Floor at 1 so a tab is never squeezed to zero width (it would vanish
        // and become unclickable); cap at the configured per-tab maximum.
        let per_tab = (available_cells / number_of_tabs).max(1);
        per_tab.min(tab_max_width)
    }
}

/// Per-tab widths for `tab_bar_fill_width`: the free cells split evenly,
/// with the first `available % n` tabs one cell wider, so the tabs end
/// exactly where the free space does. A tab never drops below 1 cell, as in
/// `tab_width_budget`. Empty when there are no tabs.
fn fill_tab_widths(title_width: usize, controls_width: usize, number_of_tabs: usize) -> Vec<usize> {
    if number_of_tabs == 0 {
        return vec![];
    }
    let available_cells = title_width.saturating_sub(controls_width);
    let base = available_cells / number_of_tabs;
    let extra = available_cells % number_of_tabs;
    (0..number_of_tabs)
        .map(|idx| (base + usize::from(idx < extra)).max(1))
        .collect()
}

/// Cuts a retro tab's cells to its budget and, when the bar is filled,
/// pads it with blank cells in the tab's own colors up to that budget.
fn fit_tab_line(line: &mut Line, budget: usize, fill: bool, attrs: &CellAttributes) {
    if line.len() > budget {
        line.resize(budget, SEQ_ZERO);
    }
    if fill {
        while line.len() < budget {
            let end = line.len();
            line.insert_cell(
                end,
                Cell::blank_with_attrs(attrs.clone()),
                end + 1,
                SEQ_ZERO,
            );
        }
    }
}

/// Breaks a tab title over the lines of a side tab, `width` cells each. Words
/// stay whole; what does not fit on the last line becomes an ellipsis.
fn wrap_title(title: &Line, width: usize, max_lines: usize) -> Vec<Line> {
    let width = width.max(1);
    let max_lines = max_lines.max(1);
    let mut cells: Vec<Cell> = title.visible_cells().map(|c| c.as_cell()).collect();
    while cells.last().is_some_and(|c| c.str().trim().is_empty()) {
        cells.pop();
    }
    let lead = cells
        .iter()
        .take_while(|c| c.str().trim().is_empty())
        .count();
    cells.drain(..lead);
    if cells.is_empty() {
        return vec![];
    }

    let mut lines: Vec<Vec<Cell>> = vec![vec![]];
    for cell in cells {
        let line = lines.last_mut().expect("starts with one line");
        let used: usize = line.iter().map(|c| c.width()).sum();
        if used + cell.width() <= width {
            line.push(cell);
            continue;
        }
        if cell.str() == " " {
            lines.push(vec![]);
            continue;
        }
        // The break falls after the last space or path separator, unless the
        // line has none.
        let keep = line
            .iter()
            .rposition(|c| matches!(c.str(), " " | "/" | "-" | "_" | "\u{b7}" | "\u{2219}"))
            .map_or(line.len(), |idx| idx + 1);
        let mut next = line.split_off(keep);
        next.push(cell);
        lines.push(next);
    }
    lines.retain(|line| !line.is_empty());

    if lines.len() > max_lines {
        let rest = lines.split_off(max_lines);
        let last = lines.last_mut().expect("at least one line");
        last.extend(rest.into_iter().flatten());
        let attrs = last.last().map(|c| c.attrs().clone()).unwrap_or_default();
        while last.iter().map(|c| c.width()).sum::<usize>() + 1 > width {
            last.pop();
        }
        last.push(Cell::new_grapheme("\u{2026}", attrs, None));
    }

    lines
        .into_iter()
        .map(|cells| {
            let mut spaced = vec![];
            for cell in cells {
                let blanks = cell.width().saturating_sub(1);
                let attrs = cell.attrs().clone();
                spaced.push(cell);
                // A wide cell is followed by a blank, as in parse_status_text.
                spaced.extend((0..blanks).map(|_| Cell::blank_with_attrs(attrs.clone())));
            }
            Line::from_cells(spaced, SEQ_ZERO)
        })
        .collect()
}

/// Everything a tab's title needs that is the same for every tab.
struct TabTitles<'a> {
    tab_info: &'a [TabInformation],
    pane_info: &'a [PaneInformation],
    config: &'a ConfigHandle,
    /// Width handed to the `format-tab-title` callback.
    max_width: usize,
    batch: BatchTabTitles,
    #[cfg(feature = "remote")]
    remote: Option<BatchTabTitles>,
    active_attrs: CellAttributes,
    inactive_attrs: CellAttributes,
    inactive_hover_attrs: CellAttributes,
}

impl TabTitles<'_> {
    fn attrs(&self, active: bool, hover: bool) -> &CellAttributes {
        if active {
            &self.active_attrs
        } else if hover {
            &self.inactive_hover_attrs
        } else {
            &self.inactive_attrs
        }
    }

    fn cells(&self, title: &TitleText, attrs: &CellAttributes) -> Line {
        let esc = format_as_escapes(title.items.clone()).expect("already parsed ok above");
        parse_status_text(
            &esc,
            if self.config.use_fancy_tab_bar {
                CellAttributes::default()
            } else {
                attrs.clone()
            },
        )
    }

    /// The tab's title at rest, also sent to the web page's tab bar.
    fn normal(&self, tab_idx: usize, active: bool) -> Line {
        let tab = &self.tab_info[tab_idx];
        let title = compute_tab_title_from_precomputed(
            tab,
            self.config,
            self.batch.titles.get(tab_idx).cloned().flatten(),
        );
        #[cfg(feature = "remote")]
        {
            let remote_title = self.remote.as_ref().map(|batch| {
                compute_tab_title_from_precomputed(
                    tab,
                    self.config,
                    batch.titles.get(tab_idx).cloned().flatten(),
                )
            });
            kaku_remote::publish_tab_title(
                tab.tab_id.into(),
                &title_plain_text(remote_title.as_ref().unwrap_or(&title)),
            );
            let agent = self
                .config
                .show_agent_title
                .then(|| tab_agent_title(tab))
                .flatten();
            crate::termwindow::render::agent_title::publish_agent_title(tab.tab_id, agent.as_ref());
        }
        self.cells(&title, self.attrs(active, false))
    }

    /// The title under the pointer. The normal callback may return nil to opt
    /// into the default title while still customizing the hover state, and
    /// the SSH fallback follows the same policy as the normal title.
    fn hovered(&self, tab_idx: usize, active: bool) -> Line {
        let tab = &self.tab_info[tab_idx];
        let is_ssh_tab = ssh_destination_for_default_title(tab, self.config).is_some();
        let precomputed = if self.batch.callback_present && !is_ssh_tab {
            call_format_tab_title_hover(
                tab,
                self.tab_info,
                self.pane_info,
                self.config,
                self.max_width,
            )
        } else {
            None
        };
        let title = compute_tab_title_from_precomputed(tab, self.config, precomputed);
        self.cells(&title, self.attrs(active, true))
    }
}

impl TabBarState {
    pub fn default() -> Self {
        Self {
            lines: vec![Line::with_width(1, SEQ_ZERO)],
            items: vec![TabEntry::in_row(
                TabBarItem::None,
                Line::from_text(" ", &CellAttributes::blank(), 1, None),
                Progress::None,
                1,
                1,
                0,
            )],
            close_slots: vec![],
            background: CellAttributes::blank(),
            side: None,
        }
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    pub fn entries(&self) -> &[TabEntry] {
        &self.items
    }

    pub fn side(&self) -> Option<&SideLayout> {
        self.side.as_ref()
    }

    pub fn items(&self) -> &[TabEntry] {
        &self.items
    }

    fn integrated_title_buttons(
        mouse_x: Option<usize>,
        x: &mut usize,
        config: &ConfigHandle,
        items: &mut Vec<TabEntry>,
        line: &mut Line,
        colors: &TabBarColors,
    ) {
        let default_cell = if config.use_fancy_tab_bar {
            CellAttributes::default()
        } else {
            colors.new_tab().as_cell_attributes()
        };

        let default_cell_hover = if config.use_fancy_tab_bar {
            CellAttributes::default()
        } else {
            colors.new_tab_hover().as_cell_attributes()
        };

        let window_hide =
            parse_status_text(&config.tab_bar_style.window_hide, default_cell.clone());
        let window_hide_hover = parse_status_text(
            &config.tab_bar_style.window_hide_hover,
            default_cell_hover.clone(),
        );

        let window_maximize =
            parse_status_text(&config.tab_bar_style.window_maximize, default_cell.clone());
        let window_maximize_hover = parse_status_text(
            &config.tab_bar_style.window_maximize_hover,
            default_cell_hover.clone(),
        );

        let window_close =
            parse_status_text(&config.tab_bar_style.window_close, default_cell.clone());
        let window_close_hover = parse_status_text(
            &config.tab_bar_style.window_close_hover,
            default_cell_hover.clone(),
        );

        for button in &config.integrated_title_buttons {
            use IntegratedTitleButton as Button;
            let title = match button {
                Button::Hide => {
                    let hover = is_tab_hover(mouse_x, *x, window_hide_hover.len());

                    if hover {
                        &window_hide_hover
                    } else {
                        &window_hide
                    }
                }
                Button::Maximize => {
                    let hover = is_tab_hover(mouse_x, *x, window_maximize_hover.len());

                    if hover {
                        &window_maximize_hover
                    } else {
                        &window_maximize
                    }
                }
                Button::Close => {
                    let hover = is_tab_hover(mouse_x, *x, window_close_hover.len());

                    if hover {
                        &window_close_hover
                    } else {
                        &window_close
                    }
                }
            };

            line.append_line(title.to_owned(), SEQ_ZERO);

            let width = title.len();
            items.push(TabEntry::in_row(
                TabBarItem::WindowButton(*button),
                title.to_owned(),
                Progress::None,
                *x,
                width,
                0,
            ));

            *x += width;
        }
    }

    /// Build a new tab bar from the current state.
    /// `mouse` is the cell under the pointer, as (column, row) within the bar.
    /// `spec` is the space the bar has; a plain number is one row that wide.
    pub fn new(
        spec: impl Into<TabBarSpec>,
        mouse: Option<(usize, usize)>,
        tab_info: &[TabInformation],
        pane_info: &[PaneInformation],
        is_fullscreen: bool,
        colors: Option<&TabBarColors>,
        config: &ConfigHandle,
        left_status: &str,
        right_status: &str,
        close_buttons: bool,
    ) -> Self {
        let spec = spec.into();
        let colors = colors.cloned().unwrap_or_else(TabBarColors::default);
        let new_tab_attrs = colors.new_tab().as_cell_attributes();
        let new_tab_hover_attrs = colors.new_tab_hover().as_cell_attributes();

        let new_tab = parse_status_text(
            &config.tab_bar_style.new_tab,
            if config.use_fancy_tab_bar {
                CellAttributes::default()
            } else {
                new_tab_attrs.clone()
            },
        );
        let new_tab_hover = parse_status_text(
            &config.tab_bar_style.new_tab_hover,
            if config.use_fancy_tab_bar {
                CellAttributes::default()
            } else {
                new_tab_hover_attrs.clone()
            },
        );

        let mut active_tab_no = 0;
        if config.show_tabs_in_tab_bar {
            for tab in tab_info {
                if tab.is_active {
                    active_tab_no = tab.tab_index;
                }
            }
        }
        let number_of_tabs = if config.show_tabs_in_tab_bar {
            tab_info.len()
        } else {
            0
        };
        // Touch Mode keeps cells at the end of every tab for a drawn close
        // button; the retro bar has no hover to reveal one.
        let close_cells = if close_buttons && !config.use_fancy_tab_bar {
            CLOSE_BUTTON_CELLS
        } else {
            0
        };
        let background = CellAttributes::default()
            .set_background(ColorSpec::TrueColor(*colors.background()))
            .clone();

        // Pre-compute all tab titles in a single Lua scope to avoid serializing
        // Config, tabs, and panes sequences once per tab.
        let titles = |max_width: usize| TabTitles {
            tab_info,
            pane_info,
            config,
            max_width,
            batch: if number_of_tabs > 0 {
                call_format_tab_titles_batch(tab_info, pane_info, config, max_width)
            } else {
                BatchTabTitles::without_callback(0)
            },
            #[cfg(feature = "remote")]
            remote: None,
            active_attrs: colors.active_tab().as_cell_attributes(),
            inactive_attrs: colors.inactive_tab().as_cell_attributes(),
            inactive_hover_attrs: colors.inactive_tab_hover().as_cell_attributes(),
        };
        // The page's tab bar scrolls, so it gets titles cut at
        // `tab_max_width`, not at this window's share per tab: eleven tabs in
        // one window sent every title to the page as "www/m…". A filled bar
        // can give a tab more than `tab_max_width`, which the page must not get
        // either.
        #[cfg(feature = "remote")]
        let titles = |max_width: usize| {
            let mut titles = titles(max_width);
            if config.remote.enabled
                && titles.batch.callback_present
                && max_width != config.tab_max_width
            {
                titles.remote = Some(call_format_tab_titles_batch(
                    tab_info,
                    pane_info,
                    config,
                    config.tab_max_width,
                ));
            }
            titles
        };

        if spec.position.is_side() {
            return Self::new_side(
                spec,
                mouse,
                number_of_tabs,
                active_tab_no,
                titles,
                (&new_tab, &new_tab_attrs),
                (&new_tab_hover, &new_tab_hover_attrs),
                close_cells,
                background,
                config,
            );
        }

        let use_integrated_title_buttons = config
            .window_decorations
            .contains(window::WindowDecorations::INTEGRATED_BUTTONS);

        // We ultimately want to produce a line looking like this:
        // ` | tab1-title x | tab2-title x |  +      . - X `
        // Where the `+` sign will spawn a new tab (or show a context
        // menu with tab creation options) and the other three chars
        // are symbols representing minimize, maximize and close.
        // With more rows, the window buttons and left status stay on the
        // first and the new-tab button and right status go to the last.

        // A top bar starts after the space it keeps for the native traffic
        // lights and after the left status, so tabs get only what is left;
        // otherwise a narrow window pushes the last tab and the new-tab
        // button past its right edge.
        let native_buttons_cells = if use_integrated_title_buttons
            && config.integrated_title_button_style == IntegratedTitleButtonStyle::MacOsNative
            && !config.use_fancy_tab_bar
            && !config.tab_bar_at_bottom
            && !is_fullscreen
        {
            NATIVE_TITLE_BUTTONS_CELLS
        } else {
            0
        };
        // Title buttons Tanku draws itself sit on the same row at either end.
        let drawn_buttons = use_integrated_title_buttons
            && config.integrated_title_button_style != IntegratedTitleButtonStyle::MacOsNative;
        let drawn_buttons_cells = if drawn_buttons {
            drawn_title_buttons_cells(config)
        } else {
            0
        };
        let left_status_cells = parse_status_text(left_status, CellAttributes::default()).len();

        // Tab titles are rendered contiguously; only reserve width for controls
        // that are actually shown.
        let row_tabs = wrap_tabs(number_of_tabs, spec.rows);
        let last_row = row_tabs.len() - 1;
        let reserved_cells = |row: usize| {
            let mut cells = close_cells * row_tabs[row].len();
            if row == 0 {
                cells += native_buttons_cells + drawn_buttons_cells + left_status_cells;
            }
            if row == last_row && config.show_new_tab_button_in_tab_bar {
                cells += new_tab.len();
            }
            cells
        };
        // With tab_bar_fill_width the retro tabs share every free cell of
        // their row: each tab gets its own width and is padded out to it.
        let fill = config.tab_bar_fill_width && !config.use_fancy_tab_bar;
        let tab_budgets: Vec<usize> = row_tabs
            .iter()
            .enumerate()
            .flat_map(|(row, tabs)| {
                if fill {
                    fill_tab_widths(spec.cols, reserved_cells(row), tabs.len())
                } else {
                    let budget = tab_width_budget(
                        spec.cols,
                        reserved_cells(row),
                        tabs.len(),
                        config.tab_max_width,
                        config.use_fancy_tab_bar,
                    );
                    vec![budget; tabs.len()]
                }
            })
            .collect();
        // The narrowest share, so no title is cut past its trailing cell.
        let tab_title_max_width_for_callback = tab_budgets
            .iter()
            .copied()
            .min()
            .filter(|&width| width != usize::MAX)
            .unwrap_or(config.tab_max_width.max(1));
        let titles = titles(tab_title_max_width_for_callback);

        let black_cell = Cell::blank_with_attrs(background.clone());
        let mut lines = vec![];
        let mut items = vec![];
        let mut close_slots = vec![];

        for (row, tabs) in row_tabs.iter().enumerate() {
            let mouse_x = mouse.filter(|&(_, y)| y == row).map(|(x, _)| x);
            let mut title_width = spec.cols;
            let mut line = Line::with_width(0, SEQ_ZERO);
            let mut x = 0;

            if row == 0 {
                for _ in 0..native_buttons_cells {
                    line.insert_cell(0, black_cell.clone(), title_width, SEQ_ZERO);
                    x += 1;
                }

                if drawn_buttons
                    && config.integrated_title_button_alignment
                        == IntegratedTitleButtonAlignment::Left
                {
                    Self::integrated_title_buttons(
                        mouse_x, &mut x, config, &mut items, &mut line, &colors,
                    );
                }

                let left_status_line = parse_status_text(left_status, background.clone());
                if left_status_line.len() > 0 {
                    items.push(TabEntry::in_row(
                        TabBarItem::LeftStatus,
                        left_status_line.clone(),
                        Progress::None,
                        x,
                        left_status_line.len(),
                        row,
                    ));
                    x += left_status_line.len();
                    line.append_line(left_status_line, SEQ_ZERO);
                }
            }

            for tab_idx in tabs.clone() {
                let active = tab_idx == active_tab_no;
                let budget = tab_budgets[tab_idx];
                let tab_start_idx = x;

                let mut attrs = titles.attrs(active, false);
                let mut tab_line = titles.normal(tab_idx, active);
                fit_tab_line(&mut tab_line, budget, fill, attrs);
                if is_tab_hover(mouse_x, x, tab_line.len()) {
                    attrs = titles.attrs(active, true);
                    tab_line = titles.hovered(tab_idx, active);
                    fit_tab_line(&mut tab_line, budget, fill, attrs);
                }
                let mut width = tab_line.len();
                let title = tab_line.clone();
                if close_cells > 0 {
                    close_slots.push(CloseSlot {
                        tab_idx,
                        active,
                        x: tab_start_idx + width,
                        width: close_cells,
                        row,
                        rows: 1,
                    });
                    for _ in 0..close_cells {
                        let end = tab_line.len();
                        tab_line.insert_cell(
                            end,
                            Cell::blank_with_attrs(attrs.clone()),
                            end + 1,
                            SEQ_ZERO,
                        );
                    }
                    width += close_cells;
                }

                items.push(TabEntry::in_row(
                    TabBarItem::Tab { tab_idx, active },
                    title,
                    tab_info[tab_idx].progress.clone(),
                    tab_start_idx,
                    width,
                    row,
                ));

                line.append_line(tab_line, SEQ_ZERO);
                x += width;
            }

            // New tab button
            if row == last_row && config.show_new_tab_button_in_tab_bar {
                let hover = is_tab_hover(mouse_x, x, new_tab_hover.len());
                let new_tab_button = if hover { &new_tab_hover } else { &new_tab };
                let width = new_tab_button.len();
                line.append_line(new_tab_button.clone(), SEQ_ZERO);
                items.push(TabEntry::in_row(
                    TabBarItem::NewTabButton,
                    new_tab_button.clone(),
                    Progress::None,
                    x,
                    width,
                    row,
                ));
                x += width;
            }

            // Reserve place for integrated title buttons
            let buttons_right = row == 0
                && drawn_buttons
                && config.integrated_title_button_alignment
                    == IntegratedTitleButtonAlignment::Right;
            if buttons_right {
                title_width = title_width.saturating_sub(drawn_buttons_cells);
            }

            let status_space_available = title_width.saturating_sub(x);
            let mut right_status_line = parse_status_text(
                if row == last_row { right_status } else { "" },
                background.clone(),
            );
            items.push(TabEntry::in_row(
                TabBarItem::RightStatus,
                right_status_line.clone(),
                Progress::None,
                x,
                status_space_available,
                row,
            ));

            if right_status_line.len() > status_space_available {
                let excess = right_status_line.len() - status_space_available;
                right_status_line = right_status_line.split_off(excess, SEQ_ZERO);
            }

            line.append_line(right_status_line, SEQ_ZERO);
            while line.len() < title_width {
                line.insert_cell(x, black_cell.clone(), title_width, SEQ_ZERO);
            }

            if buttons_right {
                x = title_width;
                Self::integrated_title_buttons(
                    mouse_x, &mut x, config, &mut items, &mut line, &colors,
                );
            }
            lines.push(line);
        }

        Self {
            lines,
            items,
            close_slots,
            background,
            side: None,
        }
    }

    /// A left or right bar: tabs stacked from the top, each `spec.lines` rows
    /// tall with its title wrapped inside, then the new-tab button.
    #[allow(clippy::too_many_arguments)]
    fn new_side<'a>(
        spec: TabBarSpec,
        mouse: Option<(usize, usize)>,
        number_of_tabs: usize,
        active_tab_no: usize,
        titles: impl Fn(usize) -> TabTitles<'a>,
        new_tab: (&Line, &CellAttributes),
        new_tab_hover: (&Line, &CellAttributes),
        close_cells: usize,
        background: CellAttributes,
        config: &ConfigHandle,
    ) -> Self {
        let layout = SideLayout::new(
            number_of_tabs,
            spec.rows,
            spec.lines,
            spec.first,
            config.show_new_tab_button_in_tab_bar,
        );
        // One blank cell on either side of the text.
        let text_cols = spec.cols.saturating_sub(close_cells + 2).max(1);
        // The callback adds a leading blank and keeps a trailing cell for the
        // attention dot. On a single line the dot uses the blank on the right;
        // over more lines it is part of the wrapped text.
        let dot_cells = usize::from(layout.lines == 1);
        let titles = titles(text_cols * layout.lines + 1 + dot_cells);
        // The tab's own fill is drawn once, behind the text, so cells in that
        // color stay clear; they would show twice in a transparent window.
        let wrap = |title: &Line, fill: &CellAttributes| {
            let mut lines = wrap_title(title, text_cols + dot_cells, layout.lines);
            for cell in lines.iter_mut().flat_map(|line| line.cells_mut()) {
                if cell.attrs().background() == fill.background() {
                    cell.attrs_mut().set_background(ColorAttribute::Default);
                }
            }
            lines
        };

        let mut items = vec![];
        let mut close_slots = vec![];

        for tab_idx in 0..number_of_tabs {
            let active = tab_idx == active_tab_no;
            // Also for a tab out of view: the web page shows its title.
            let mut title = titles.normal(tab_idx, active);
            let Some(row) = layout.row_of(tab_idx) else {
                continue;
            };
            let hover =
                mouse.is_some_and(|(x, y)| x < spec.cols && y >= row && y < row + layout.lines);
            if hover {
                title = titles.hovered(tab_idx, active);
            }
            let fill = titles.attrs(active, hover);
            items.push(TabEntry {
                item: TabBarItem::Tab { tab_idx, active },
                text: wrap(&title, fill),
                title,
                progress: titles.tab_info[tab_idx].progress.clone(),
                x: 0,
                width: spec.cols,
                row,
                rows: layout.lines,
                fill: Some(fill.clone()),
            });
            if close_cells > 0 {
                close_slots.push(CloseSlot {
                    tab_idx,
                    active,
                    x: spec.cols.saturating_sub(close_cells),
                    width: close_cells,
                    row,
                    rows: layout.lines,
                });
            }
        }

        if let Some(row) = layout.new_tab_row {
            let hover = mouse.is_some_and(|(x, y)| x < spec.cols && y == row);
            let (title, attrs) = if hover { new_tab_hover } else { new_tab };
            items.push(TabEntry {
                item: TabBarItem::NewTabButton,
                title: title.clone(),
                progress: Progress::None,
                x: 0,
                width: spec.cols,
                row,
                rows: 1,
                text: wrap(title, attrs),
                fill: Some(attrs.clone()),
            });
        }

        Self {
            lines: vec![],
            items,
            close_slots,
            background,
            side: Some(layout),
        }
    }

    /// Click areas in window pixels; `left` and `top` are the bar's corner.
    pub fn compute_ui_items(
        &self,
        left: usize,
        top: usize,
        cell_height: usize,
        cell_width: usize,
    ) -> Vec<UIItem> {
        let mut items = vec![];

        for entry in self.items.iter() {
            items.push(UIItem {
                x: left + entry.x * cell_width,
                width: entry.width * cell_width,
                y: top + entry.row * cell_height,
                height: entry.rows * cell_height,
                item_type: UIItemType::TabBar(entry.item),
            });
        }
        // Last, so hit testing (which searches from the end) finds the close
        // button before the tab under it.
        for slot in self.close_slots.iter() {
            items.push(UIItem {
                x: left + slot.x * cell_width,
                width: slot.width * cell_width,
                y: top + slot.row * cell_height,
                height: slot.rows * cell_height,
                item_type: UIItemType::CloseTab(slot.tab_idx),
            });
        }

        items
    }

    /// Splits a top or bottom bar for a tab drag: its rows with each lifted
    /// tab's cells filled with the bar background, and the lifted tabs, so
    /// those can be drawn at pixel offsets above the bar instead of on its
    /// cell grid.
    pub fn lift_tabs(&self, lifted: impl Fn(usize) -> bool) -> (Vec<Line>, Vec<LiftedTab>) {
        let mut base = self.lines.clone();
        let blank = Cell::blank_with_attrs(self.background.clone());
        let mut tabs = vec![];
        for entry in self.items.iter() {
            let TabBarItem::Tab { tab_idx, .. } = entry.item else {
                continue;
            };
            let Some(line) = base.get_mut(entry.row) else {
                continue;
            };
            let end = (entry.x + entry.width).min(line.len());
            if !lifted(tab_idx) || entry.x >= end {
                continue;
            }
            tabs.push(LiftedTab {
                tab_idx,
                x: entry.x,
                row: entry.row,
                line: self.lines[entry.row].columns_as_line(entry.x..end),
            });
            // Not fill_range: it prunes trailing blanks, shortening the bar.
            for col in entry.x..end {
                line.set_cell(col, blank.clone(), SEQ_ZERO);
            }
        }
        (base, tabs)
    }

    /// Touch Mode close buttons.
    pub fn close_slots(&self) -> &[CloseSlot] {
        &self.close_slots
    }

    /// The bar's own background.
    pub fn background(&self) -> &CellAttributes {
        &self.background
    }
}

pub fn parse_status_text(text: &str, default_cell: CellAttributes) -> Line {
    let mut pen = default_cell.clone();
    let mut cells = vec![];
    let mut ignoring = false;
    let mut print_buffer = String::new();

    fn flush_print(buf: &mut String, cells: &mut Vec<Cell>, pen: &CellAttributes) {
        for g in Graphemes::new(buf.as_str()) {
            let cell = Cell::new_grapheme(g, pen.clone(), None);
            let width = cell.width();
            cells.push(cell);
            for _ in 1..width {
                // Line/Screen expect double wide graphemes to be followed by a blank in
                // the next column position, otherwise we'll render incorrectly
                cells.push(Cell::blank_with_attrs(pen.clone()));
            }
        }
        buf.clear();
    }

    let mut parser = Parser::new();
    parser.parse(text.as_bytes(), |action| {
        if ignoring {
            return;
        }
        match action {
            Action::Print(c) => print_buffer.push(c),
            Action::PrintString(s) => print_buffer.push_str(&s),
            Action::Control(c) => {
                flush_print(&mut print_buffer, &mut cells, &pen);
                match c {
                    ControlCode::CarriageReturn | ControlCode::LineFeed => {
                        ignoring = true;
                    }
                    _ => {}
                }
            }
            Action::CSI(csi) => {
                flush_print(&mut print_buffer, &mut cells, &pen);
                match csi {
                    CSI::Sgr(sgr) => match sgr {
                        Sgr::Reset => pen = default_cell.clone(),
                        Sgr::Intensity(i) => {
                            pen.set_intensity(i);
                        }
                        Sgr::Underline(u) => {
                            pen.set_underline(u);
                        }
                        Sgr::Overline(o) => {
                            pen.set_overline(o);
                        }
                        Sgr::VerticalAlign(o) => {
                            pen.set_vertical_align(o);
                        }
                        Sgr::Blink(b) => {
                            pen.set_blink(b);
                        }
                        Sgr::Italic(i) => {
                            pen.set_italic(i);
                        }
                        Sgr::Inverse(inverse) => {
                            pen.set_reverse(inverse);
                        }
                        Sgr::Invisible(invis) => {
                            pen.set_invisible(invis);
                        }
                        Sgr::StrikeThrough(strike) => {
                            pen.set_strikethrough(strike);
                        }
                        Sgr::Foreground(col) => {
                            if let ColorSpec::Default = col {
                                pen.set_foreground(default_cell.foreground());
                            } else {
                                pen.set_foreground(col);
                            }
                        }
                        Sgr::Background(col) => {
                            if let ColorSpec::Default = col {
                                pen.set_background(default_cell.background());
                            } else {
                                pen.set_background(col);
                            }
                        }
                        Sgr::UnderlineColor(col) => {
                            pen.set_underline_color(col);
                        }
                        Sgr::Font(_) => {}
                    },
                    _ => {}
                }
            }
            Action::OperatingSystemCommand(_)
            | Action::DeviceControl(_)
            | Action::Esc(_)
            | Action::KittyImage(_)
            | Action::XtGetTcap(_)
            | Action::Sixel(_) => {
                flush_print(&mut print_buffer, &mut cells, &pen);
            }
        }
    });
    flush_print(&mut print_buffer, &mut cells, &pen);
    Line::from_cells(cells, SEQ_ZERO)
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;

    /// Held by every test that sets, clears or replaces the process-wide
    /// configuration or its file override, so cargo's parallel runner cannot
    /// swap one test's config out in the middle of another (a reload here
    /// turned the tab index off under the SSH title test).
    pub(crate) static CONFIG_TEST_LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

    #[test]
    fn lifting_a_dragged_tab_leaves_bar_background_and_keeps_its_cells() {
        let background = CellAttributes::default()
            .set_background(ColorSpec::PaletteIndex(4))
            .clone();
        let tab = |tab_idx, x, width| {
            TabEntry::in_row(
                TabBarItem::Tab {
                    tab_idx,
                    active: tab_idx == 1,
                },
                Line::from_text(" ", &CellAttributes::blank(), SEQ_ZERO, None),
                Progress::None,
                x,
                width,
                0,
            )
        };
        let bar = TabBarState {
            lines: vec![Line::from_text(
                "[aa][bbb][c] ",
                &CellAttributes::blank(),
                SEQ_ZERO,
                None,
            )],
            items: vec![tab(0, 0, 4), tab(1, 4, 5), tab(2, 9, 3)],
            close_slots: vec![],
            background: background.clone(),
            side: None,
        };

        let (base, lifted) = bar.lift_tabs(|idx| idx == 1);
        let base = &base[0];
        assert_eq!(base.len(), bar.lines()[0].len());
        assert_eq!(base.as_str(), "[aa]     [c] ");
        for col in 4..9 {
            assert_eq!(base.get_cell(col).unwrap().attrs(), &background);
        }
        assert_eq!(lifted.len(), 1);
        let tab = &lifted[0];
        assert_eq!((tab.tab_idx, tab.x, tab.row), (1, 4, 0));
        assert_eq!(tab.line.as_str(), "[bbb]");

        // Nothing lifted: the bar is drawn exactly as built.
        let (base, lifted) = bar.lift_tabs(|_| false);
        assert_eq!(&base, bar.lines());
        assert!(lifted.is_empty());
    }

    #[test]
    fn ssh_pane_titles_keep_the_formatter_on_hover() -> anyhow::Result<()> {
        let _config = CONFIG_TEST_LOCK.lock();
        config::designate_this_as_the_main_thread();
        let config_file = tempfile::NamedTempFile::new()?;
        let mut tab = make_tab(0, 0, false, "");
        let mut user_vars = std::collections::HashMap::new();
        user_vars.insert("WEZTERM_PROG".to_string(), "ssh test-host".to_string());
        let pane = PaneInformation {
            pane_id: 10000.into(),
            pane_index: 0,
            is_active: true,
            is_zoomed: false,
            has_unseen_output: false,
            left: 0,
            top: 0,
            width: 80,
            height: 24,
            pixel_width: 0,
            pixel_height: 0,
            title: "application-title".to_string(),
            user_vars,
            progress: Progress::None,
        };
        // The second write would wake the config watcher, whose reload 100ms
        // later supersedes ours if ours is still loading on a slow runner,
        // and the assertion then reads the first file's value.
        for enabled in [false, true] {
            std::fs::write(
                config_file.path(),
                format!(
                    r#"
local wezterm = require 'wezterm'
wezterm.on('format-tab-title', function() return ' Lua title ' end)
return {{ use_fancy_tab_bar = false, show_new_tab_button_in_tab_bar = false,
          tab_bar_fill_width = false, show_tab_index_in_tab_bar = true,
          automatically_reload_config = false, tab_title_use_pane_title = {} }}
"#,
                    enabled
                ),
            )?;
            config::set_config_file_override(config_file.path());
            config::reload();
            let config = config::configuration_result()?;
            assert_eq!(config.tab_title_use_pane_title, enabled);
            // The second title is the terminal default: no program has set one
            // yet, so the opt-in has nothing to show and SSH stays in charge (#566).
            for (pane_title, app_title_set) in
                [("application-title", true), (DEFAULT_PANE_TITLE, false)]
            {
                let mut pane = pane.clone();
                pane.title = pane_title.to_string();
                tab.active_pane = Some(pane.clone());
                let tabs = [tab.clone()];
                let panes = [pane.clone()];
                let normal =
                    TabBarState::new(80, None, &tabs, &panes, false, None, &config, "", "", false);
                let normal_tab = normal
                    .items
                    .iter()
                    .find(|entry| matches!(entry.item, TabBarItem::Tab { .. }))
                    .expect("tab entry");
                let hovered = TabBarState::new(
                    80,
                    Some((normal_tab.x, 0)),
                    &tabs,
                    &panes,
                    false,
                    None,
                    &config,
                    "",
                    "",
                    false,
                );
                let hovered_tab = hovered
                    .items
                    .iter()
                    .find(|entry| matches!(entry.item, TabBarItem::Tab { .. }))
                    .expect("hovered tab entry");
                if enabled && app_title_set {
                    assert_eq!(normal_tab.title.as_str(), " Lua title ");
                } else {
                    assert!(normal_tab.title.as_str().contains("test-host"));
                    // The SSH path skips Lua, so it must keep the tab index itself.
                    assert!(normal_tab.title.as_str().starts_with(" 1:"));
                }
                assert_eq!(normal_tab.title.as_str(), hovered_tab.title.as_str());
                assert_eq!(normal_tab.width, hovered_tab.width);
            }
        }
        Ok(())
    }

    fn plain_text(title: &TitleText) -> String {
        title
            .items
            .iter()
            .filter_map(|item| match item {
                FormatItem::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    fn make_tab(tab_id: usize, tab_index: usize, is_active: bool, title: &str) -> TabInformation {
        TabInformation {
            tab_id: tab_id.into(),
            tab_index,
            is_active,
            is_last_active: false,
            active_pane: None,
            progress: Progress::None,
            has_unread_bell: false,
            window_id: 0,
            tab_title: title.to_string(),
        }
    }

    #[test]
    fn default_tab_title_uses_one_trailing_status_cell() {
        let config = ConfigHandle::default_config();
        let mut tab = make_tab(0, 0, false, "claude");

        let idle = build_default_title(&tab, &config, "claude", false, false);
        assert!(plain_text(&idle).ends_with(' '));

        // A running pane deliberately shows nothing: only attention gets a dot.
        tab.progress = Progress::Indeterminate;
        let running = build_default_title(&tab, &config, "claude", false, false);
        assert!(plain_text(&running).ends_with(' '));

        tab.progress = Progress::Paused;
        let attention = build_default_title(&tab, &config, "claude", false, false);
        assert!(plain_text(&attention).ends_with('\u{2022}'));
    }

    #[test]
    fn unread_bell_uses_the_same_trailing_status_cell() {
        let config = ConfigHandle::default_config();
        let mut tab = make_tab(0, 0, false, "shell");
        tab.has_unread_bell = true;

        let title = build_default_title(&tab, &config, "shell", false, false);
        assert_eq!(plain_text(&title).matches('\u{2022}').count(), 1);
        assert!(plain_text(&title).ends_with('\u{2022}'));
    }

    #[test]
    fn tab_width_budget_caps_single_tab_to_max() {
        // One tab in a wide window is capped at tab_max_width, not the window.
        assert_eq!(tab_width_budget(200, 0, 1, 25, false), 25);
    }

    #[test]
    fn tab_width_budget_divides_narrow_window_evenly() {
        // 6 tabs sharing 60 cells -> 10 each, under the 25 cap.
        assert_eq!(tab_width_budget(60, 0, 6, 25, false), 10);
    }

    #[test]
    fn tab_width_budget_reserves_controls() {
        // The new-tab button width is taken off the top before dividing.
        assert_eq!(tab_width_budget(64, 4, 6, 25, false), 10);
    }

    #[test]
    fn tab_width_budget_never_zero_when_crowded() {
        // Many tabs in a tiny window must still leave each tab at least 1 cell,
        // otherwise a tab renders to nothing and becomes unclickable (#439/#445).
        assert_eq!(tab_width_budget(10, 0, 40, 25, false), 1);
        // Controls wider than the window saturate to 0 available, still >= 1.
        assert_eq!(tab_width_budget(3, 8, 5, 25, false), 1);
    }

    #[test]
    fn tab_width_budget_zero_tabs_uses_max() {
        assert_eq!(tab_width_budget(80, 0, 0, 25, false), 25);
        // tab_max_width is clamped to at least 1.
        assert_eq!(tab_width_budget(80, 0, 0, 0, false), 1);
    }

    #[test]
    fn fill_tab_widths_use_every_free_cell() {
        // 21 tabs in 98 free cells: the 14 leftover cells go to the first
        // tabs instead of staying blank after the new-tab button.
        let widths = fill_tab_widths(100, 2, 21);
        assert_eq!(widths.len(), 21);
        assert_eq!(widths.iter().sum::<usize>(), 98);
        assert_eq!(widths.iter().filter(|&&w| w == 5).count(), 14);
        assert_eq!(widths.iter().filter(|&&w| w == 4).count(), 7);
        assert!(widths.windows(2).all(|pair| pair[0] >= pair[1]));
    }

    #[test]
    fn fill_tab_widths_stretch_few_tabs_past_the_max() {
        assert_eq!(fill_tab_widths(200, 2, 3), vec![66, 66, 66]);
    }

    #[test]
    fn fill_tab_widths_never_zero_when_crowded() {
        assert_eq!(fill_tab_widths(10, 0, 40), vec![1; 40]);
        assert_eq!(fill_tab_widths(3, 8, 5), vec![1; 5]);
    }

    #[test]
    fn fill_tab_widths_without_tabs_is_empty() {
        assert!(fill_tab_widths(80, 0, 0).is_empty());
    }

    #[test]
    fn tab_width_budget_fancy_bar_is_uncapped() {
        assert_eq!(tab_width_budget(80, 0, 6, 25, true), usize::MAX);
    }

    #[test]
    fn hover_hits_only_within_tab_span() {
        // Tab occupies columns [10, 15): inclusive start, exclusive end.
        assert!(!is_tab_hover(Some(9), 10, 5));
        assert!(is_tab_hover(Some(10), 10, 5));
        assert!(is_tab_hover(Some(14), 10, 5));
        assert!(!is_tab_hover(Some(15), 10, 5));
        // No mouse, or a zero-width tab, never registers a hover.
        assert!(!is_tab_hover(None, 10, 5));
        assert!(!is_tab_hover(Some(10), 10, 0));
    }

    #[test]
    fn parse_plain_ssh_target() {
        assert_eq!(
            ssh_target_from_command("ssh root@10.0.0.8").as_deref(),
            Some("10.0.0.8")
        );
    }

    #[test]
    fn parse_ssh_target_with_options() {
        assert_eq!(
            ssh_target_from_command("ssh -p 2222 -i ~/.ssh/id user@build-host").as_deref(),
            Some("build-host")
        );
    }

    #[test]
    fn ignore_non_ssh_command() {
        assert!(ssh_target_from_command("ls -la").is_none());
        assert!(ssh_target_from_command("ssh-keygen -t ed25519").is_none());
    }

    #[test]
    fn parse_other_remote_shell_targets() {
        assert_eq!(
            ssh_target_from_command("mosh alice@edge.example").as_deref(),
            Some("edge.example")
        );
        assert_eq!(
            ssh_target_from_command("mosh --ssh=ssh -p 60001 edge").as_deref(),
            Some("edge")
        );
        assert_eq!(
            ssh_target_from_command("autossh -M 20000 build@ci-box").as_deref(),
            Some("ci-box")
        );
        assert_eq!(ssh_target_from_command("et devbox:8080").as_deref(), {
            Some("devbox")
        });
    }

    #[test]
    fn process_title_ignores_shells_and_ssh() {
        assert_eq!(process_title_from_argv(&["/bin/zsh".to_string()]), None);
        assert_eq!(process_title_from_argv(&["-bash".to_string()]), None);
        assert_eq!(
            process_title_from_argv(&["ssh".to_string(), "host".to_string()]),
            None
        );
    }

    #[test]
    fn process_title_uses_command_basename() {
        assert_eq!(
            process_title_from_argv(&["/usr/local/bin/claude".to_string()]).as_deref(),
            Some("claude")
        );
    }

    #[test]
    fn process_title_hides_macos_target_triple_suffixes() {
        assert_eq!(
            process_title_from_argv(&["/usr/local/bin/codex-aarch64-apple-darwin".to_string()])
                .as_deref(),
            Some("codex")
        );
        assert_eq!(
            process_title_from_user_var("codex-x86_64-apple-darwin --resume").as_deref(),
            Some("codex")
        );
    }

    #[test]
    fn process_title_maps_claude_versioned_executable_to_claude() {
        assert_eq!(
            process_title_from_argv(&[
                "/Users/test/.local/share/claude/versions/2.1.201".to_string(),
                "--session-id".to_string(),
                "abc".to_string(),
            ])
            .as_deref(),
            Some("claude")
        );
    }

    #[test]
    fn process_title_ignores_bare_version_like_executable_names() {
        assert_eq!(
            process_title_from_argv(&["2.1.201".to_string(), "--session-id".to_string()]),
            None
        );
        assert_eq!(
            process_title_from_argv(&["/tmp/versions/2.1.201".to_string()]),
            None
        );
    }

    #[test]
    fn context_process_title_keeps_cwd_primary_without_spaces() {
        assert_eq!(
            context_process_title(Some("tanku"), Some("codex")).as_deref(),
            Some("tanku\u{00b7}codex")
        );
        assert_eq!(
            context_process_title(Some("tanku"), None).as_deref(),
            Some("tanku")
        );
        assert_eq!(
            context_process_title(None, Some("codex")).as_deref(),
            Some("codex")
        );
        assert_eq!(
            context_process_title(Some("codex"), Some("codex")).as_deref(),
            Some("codex")
        );
    }

    #[test]
    fn multi_pane_separator_is_distinct_from_context_process_separator() {
        assert_eq!(
            ["www/tanku\u{00b7}codex", "www/tanku"].join(MULTI_PANE_TITLE_SEPARATOR),
            "www/tanku\u{00b7}codex\u{2219}www/tanku"
        );
        assert_ne!(CONTEXT_PROCESS_SEPARATOR, MULTI_PANE_TITLE_SEPARATOR.trim());
    }

    #[test]
    fn plain_tab_title_keeps_multi_pane_context_for_rename() {
        assert_eq!(
            choose_plain_tab_title(
                None,
                Some("src/main.rs∙src/app.rs".to_string()),
                "src/main.rs".to_string(),
            ),
            "src/main.rs∙src/app.rs"
        );
        assert_eq!(
            choose_plain_tab_title(
                Some("server.example".to_string()),
                Some("src/main.rs∙src/app.rs".to_string()),
                "src/main.rs".to_string(),
            ),
            "server.example"
        );
    }

    #[test]
    fn process_title_keeps_package_manager_task() {
        assert_eq!(
            process_title_from_argv(&[
                "/opt/homebrew/bin/npm".to_string(),
                "run".to_string(),
                "dev".to_string(),
                "--".to_string(),
            ])
            .as_deref(),
            Some("npm run dev")
        );
    }

    #[test]
    fn process_title_never_joins_env_tokens() {
        // A process that rewrites its title (node does) squashes argv into one
        // string and KERN_PROCARGS2 parsing then leaks environment strings
        // into the remaining argv slots.
        assert_eq!(
            process_title_from_argv(&[
                "yarn".to_string(),
                "COLORFGBG=15;0".to_string(),
                "COLORTERM=truecolor".to_string(),
            ])
            .as_deref(),
            Some("yarn")
        );
        assert_eq!(
            process_title_from_argv(&["npm run dev".to_string(), "COLORFGBG=15;0".to_string()])
                .as_deref(),
            Some("npm run dev")
        );
    }

    #[test]
    fn process_title_from_user_var_command_line() {
        assert_eq!(
            process_title_from_user_var("npm run dev -- --port 3000").as_deref(),
            Some("npm run dev")
        );
        assert_eq!(
            process_title_from_user_var("claude --resume").as_deref(),
            Some("claude")
        );
        assert_eq!(
            process_title_from_user_var("vim notes.md").as_deref(),
            Some("vim")
        );
        assert_eq!(process_title_from_user_var("ssh example.com"), None);
        assert_eq!(process_title_from_user_var("zsh"), None);
        assert_eq!(
            process_title_from_user_var("pnpm install typescript").as_deref(),
            Some("pnpm install typescript")
        );
    }

    #[test]
    fn hover_title_callback_runs_even_when_normal_returns_nil() -> anyhow::Result<()> {
        let lua = mlua::Lua::new();
        let callback = lua.create_function(
            |lua,
             (_tab, _tabs, _panes, _config, hover, _max_width): (
                mlua::Value,
                mlua::Value,
                mlua::Value,
                mlua::Value,
                bool,
                usize,
            )| {
                if hover {
                    Ok(mlua::Value::String(lua.create_string("HOVER")?))
                } else {
                    Ok(mlua::Value::Nil)
                }
            },
        )?;
        config::lua::register_event(&lua, ("format-tab-title".to_string(), callback))?;

        let config = ConfigHandle::default_config();
        let tab_info = vec![make_tab(0, 0, true, "tab-0")];
        let pane_info = vec![];

        let batch =
            call_format_tab_titles_batch_with_lua(&lua, &tab_info, &pane_info, &config, 32)?;
        assert!(batch.callback_present);
        assert_eq!(batch.titles.len(), 1);
        assert!(batch.titles[0].is_none());

        let hover = call_format_tab_title_hover_with_lua(
            &lua,
            &tab_info[0],
            &tab_info,
            &pane_info,
            &config,
            32,
        )?
        .expect("hover callback should produce a title");

        assert_eq!(plain_text(&hover), "HOVER");
        Ok(())
    }

    /// A top bar in a narrow window fits every tab and the new-tab button
    /// after the space it keeps for the traffic lights and the left status.
    #[test]
    fn top_bar_fits_its_tabs_after_the_traffic_lights() -> anyhow::Result<()> {
        let _config = CONFIG_TEST_LOCK.lock();
        config::designate_this_as_the_main_thread();
        let config_file = tempfile::NamedTempFile::new()?;
        std::fs::write(
            config_file.path(),
            "return { automatically_reload_config = false, \
             use_fancy_tab_bar = false, tab_bar_at_bottom = false, \
             window_decorations = 'INTEGRATED_BUTTONS|RESIZE', tab_max_width = 48, \
             show_new_tab_button_in_tab_bar = true, \
             integrated_title_button_style = 'MacOsNative' }",
        )?;
        config::set_config_file_override(config_file.path());
        config::reload();
        let config = config::configuration_result()?;
        let tabs: Vec<_> = (0..8)
            .map(|i| make_tab(i, i, i == 5, "private/tmp"))
            .collect();
        let drawn = tempfile::NamedTempFile::new()?;
        std::fs::write(
            drawn.path(),
            "return { automatically_reload_config = false, \
             use_fancy_tab_bar = false, tab_bar_at_bottom = false, \
             window_decorations = 'INTEGRATED_BUTTONS|RESIZE', tab_max_width = 48, \
             show_new_tab_button_in_tab_bar = true, \
             integrated_title_button_style = 'Windows', \
             integrated_title_button_alignment = 'Left' }",
        )?;
        config::set_config_file_override(drawn.path());
        config::reload();
        let drawn_config = config::configuration_result()?;
        for (config, left_status) in [(&config, ""), (&config, "   "), (&drawn_config, "")] {
            let bar = TabBarState::new(
                56,
                None,
                &tabs,
                &[],
                false,
                None,
                config,
                left_status,
                "",
                false,
            );
            let end = |item: &TabBarItem| {
                bar.items
                    .iter()
                    .filter(|e| std::mem::discriminant(&e.item) == std::mem::discriminant(item))
                    .map(|e| e.x + e.width)
                    .max()
                    .expect("item present")
            };
            let last_tab = bar
                .items
                .iter()
                .filter(|e| matches!(e.item, TabBarItem::Tab { .. }))
                .map(|e| e.x + e.width)
                .max()
                .expect("tabs");
            assert!(
                last_tab <= 56,
                "last tab ends at {} with {:?}",
                last_tab,
                left_status
            );
            assert!(
                end(&TabBarItem::NewTabButton) <= 56,
                "new-tab button ends past the edge with {:?}",
                left_status
            );
        }
        Ok(())
    }

    /// Touch Mode keeps two cells at the end of every retro tab for a drawn
    /// close button, and its hit target wins over the tab beneath it.
    #[test]
    fn touch_mode_keeps_a_close_slot_at_the_end_of_each_tab() -> anyhow::Result<()> {
        let _config = CONFIG_TEST_LOCK.lock();
        config::designate_this_as_the_main_thread();
        let config_file = tempfile::NamedTempFile::new()?;
        std::fs::write(
            config_file.path(),
            "return { automatically_reload_config = false, \
             use_fancy_tab_bar = false, show_new_tab_button_in_tab_bar = false, \
             tab_bar_fill_width = false }",
        )?;
        config::set_config_file_override(config_file.path());
        config::reload();
        let config = config::configuration_result()?;
        assert!(!config.use_fancy_tab_bar);
        let tabs = [make_tab(0, 0, true, "one"), make_tab(1, 1, false, "two")];

        let plain = TabBarState::new(80, None, &tabs, &[], false, None, &config, "", "", false);
        assert!(plain.close_slots().is_empty());
        let touch = TabBarState::new(80, None, &tabs, &[], false, None, &config, "", "", true);
        let tab_entries = |bar: &TabBarState| -> Vec<(usize, usize)> {
            bar.items
                .iter()
                .filter(|e| matches!(e.item, TabBarItem::Tab { .. }))
                .map(|e| (e.x, e.width))
                .collect()
        };
        let plain_tabs = tab_entries(&plain);
        let touch_tabs = tab_entries(&touch);
        assert_eq!(touch.close_slots().len(), 2);
        for (i, slot) in touch.close_slots().iter().enumerate() {
            let (x, cells) = (slot.x, slot.width);
            assert_eq!(slot.tab_idx, i);
            assert_eq!(slot.active, i == 0);
            assert_eq!(cells, CLOSE_BUTTON_CELLS);
            // The slot follows the same title the plain bar shows.
            assert_eq!(touch_tabs[i].1, plain_tabs[i].1 + CLOSE_BUTTON_CELLS);
            assert_eq!(x + cells, touch_tabs[i].0 + touch_tabs[i].1);
        }
        let items = touch.compute_ui_items(0, 0, 20, 10);
        let hit = items.iter().rev().find(|item| {
            let x = touch.close_slots()[1].x;
            item.hit_test((x * 10 + 5) as isize, 5)
        });
        assert_eq!(
            hit.map(|i| i.item_type.clone()),
            Some(UIItemType::CloseTab(1))
        );
        Ok(())
    }

    /// With tab_bar_fill_width the retro tabs and the new-tab button reach
    /// the right edge, few tabs stretch past tab_max_width, and every tab is
    /// padded in its own colors.
    #[test]
    fn fill_width_tabs_reach_the_right_edge() -> anyhow::Result<()> {
        let _config = CONFIG_TEST_LOCK.lock();
        config::designate_this_as_the_main_thread();
        let config_file = tempfile::NamedTempFile::new()?;
        std::fs::write(
            config_file.path(),
            "return { automatically_reload_config = false, use_fancy_tab_bar = false, \
             tab_max_width = 48, tab_bar_fill_width = true, \
             show_new_tab_button_in_tab_bar = true }",
        )?;
        config::set_config_file_override(config_file.path());
        config::reload();
        let config = config::configuration_result()?;
        assert!(config.tab_bar_fill_width);

        let tab_entries = |bar: &TabBarState| -> Vec<(usize, usize)> {
            bar.items
                .iter()
                .filter(|e| matches!(e.item, TabBarItem::Tab { .. }))
                .map(|e| (e.x, e.width))
                .collect()
        };
        let new_tab_end = |bar: &TabBarState| {
            bar.items
                .iter()
                .find(|e| matches!(e.item, TabBarItem::NewTabButton))
                .map(|e| e.x + e.width)
                .expect("new-tab button")
        };

        for (count, title_width, touch) in [
            (3, 200, false),
            (21, 200, false),
            (21, 107, false),
            (4, 120, true),
        ] {
            let tabs: Vec<_> = (0..count)
                .map(|i| make_tab(i, i, i == 1, "Users/alan"))
                .collect();
            let bar = TabBarState::new(
                title_width,
                None,
                &tabs,
                &[],
                false,
                None,
                &config,
                "",
                "",
                touch,
            );
            let entries = tab_entries(&bar);
            assert_eq!(entries.len(), count);
            // Contiguous tabs, then the button, ending at the edge.
            for pair in entries.windows(2) {
                assert_eq!(pair[0].0 + pair[0].1, pair[1].0);
            }
            assert_eq!(
                new_tab_end(&bar),
                title_width,
                "{} tabs in {} cells (touch {}) leave a gap",
                count,
                title_width,
                touch
            );
            let widest = entries.iter().map(|e| e.1).max().unwrap();
            let narrowest = entries.iter().map(|e| e.1).min().unwrap();
            assert!(widest - narrowest <= 1, "uneven tabs {:?}", entries);
            if count == 3 {
                assert!(narrowest > config.tab_max_width);
            }
            if touch {
                for slot in bar.close_slots() {
                    let (x, width) = entries[slot.tab_idx];
                    assert_eq!(slot.x + slot.width, x + width);
                }
            }
        }
        Ok(())
    }

    #[test]
    fn side_titles_wrap_at_words_and_end_in_an_ellipsis() {
        let wrap = |text: &str, width, lines| -> Vec<String> {
            let line = Line::from_text(text, &CellAttributes::blank(), SEQ_ZERO, None);
            wrap_title(&line, width, lines)
                .iter()
                .map(|line| line.as_str().to_string())
                .collect()
        };
        assert_eq!(wrap("  zsh  ", 10, 3), ["zsh"]);
        assert_eq!(wrap("   ", 10, 3), Vec::<String>::new());
        assert_eq!(
            wrap("Fix the login page", 10, 3),
            ["Fix the ", "login page"]
        );
        // One word too long for a line is cut where the line ends.
        assert_eq!(wrap("abcdefghijkl", 5, 3), ["abcde", "fghij", "kl"]);
        // The last line is filled before it is cut.
        assert_eq!(
            wrap("Fix the login page now", 10, 2),
            ["Fix the ", "login pag\u{2026}"]
        );
        assert_eq!(wrap("Fix the login page", 8, 1), ["Fix the\u{2026}"]);
        // Wide characters take two cells and are never split.
        for line in wrap("\u{4fee}\u{590d}\u{767b}\u{5f55}", 5, 2) {
            assert!(unicode_column_width(&line, None) <= 6, "{:?}", line);
        }
        for (width, lines) in [(1, 1), (1, 3), (3, 2), (22, 3)] {
            let text = "Users/alan/web project with a long name";
            let wrapped = wrap(text, width, lines);
            assert!(wrapped.len() <= lines);
            assert!(wrapped.iter().all(|l| l.chars().count() <= width));
        }
    }

    /// Every cell of a wrapped bar belongs to one entry, tabs keep their
    /// order, and `+` closes the last row; a side bar stacks its tabs.
    #[test]
    fn wrapped_rows_and_side_bars_leave_no_gap() -> anyhow::Result<()> {
        use config::TabBarPosition;
        let _config = CONFIG_TEST_LOCK.lock();
        config::designate_this_as_the_main_thread();
        let config_file = tempfile::NamedTempFile::new()?;
        std::fs::write(
            config_file.path(),
            "return { automatically_reload_config = false, use_fancy_tab_bar = false, \
             tab_bar_at_bottom = true, show_new_tab_button_in_tab_bar = true }",
        )?;
        config::set_config_file_override(config_file.path());
        config::reload();
        let config = config::configuration_result()?;

        let build = |spec: TabBarSpec, mouse, count| {
            let tabs: Vec<_> = (0..count)
                .map(|i| make_tab(i, i, i == 0, "Users/alan"))
                .collect();
            TabBarState::new(spec, mouse, &tabs, &[], false, None, &config, "", "", false)
        };

        for count in [0, 1, 2, 7, 40] {
            for max_rows in 1..=3 {
                let rows = crate::tab_layout::wrapped_rows(max_rows, count);
                let spec = TabBarSpec {
                    rows,
                    ..TabBarSpec::from(120)
                };
                let bar = build(spec, None, count);
                assert_eq!(bar.lines().len(), rows);
                let mut next_tab = 0;
                for row in 0..rows {
                    assert_eq!(bar.lines()[row].len(), 120, "{count} tabs, row {row}");
                    let mut x = 0;
                    for entry in bar.entries().iter().filter(|e| e.row == row) {
                        assert_eq!(entry.x, x, "{count} tabs in {rows} rows");
                        x += entry.width;
                        if let TabBarItem::Tab { tab_idx, .. } = entry.item {
                            assert_eq!(tab_idx, next_tab);
                            next_tab += 1;
                        }
                        if matches!(entry.item, TabBarItem::NewTabButton) {
                            assert_eq!(row, rows - 1);
                        }
                    }
                    assert_eq!(x, 120);
                }
                assert_eq!(next_tab, count);
            }

            for (lines, height) in [(1, 60), (2, 30), (3, 12)] {
                let spec = TabBarSpec {
                    position: TabBarPosition::Left,
                    cols: 24,
                    rows: height,
                    lines,
                    first: 0,
                };
                let bar = build(spec, Some((0, 0)), count);
                let mut row = 0;
                for entry in bar.entries() {
                    assert_eq!((entry.x, entry.width, entry.row), (0, 24, row));
                    assert!(entry.text.len() <= entry.rows);
                    row += entry.rows;
                }
                assert!(row <= height, "{} tabs of {} lines", count, lines);
                assert_eq!(
                    bar.entries().last().map(|e| e.item),
                    Some(TabBarItem::NewTabButton)
                );
                let items = bar.compute_ui_items(100, 50, 20, 10);
                assert_eq!((items[0].x, items[0].y), (100, 50));
                assert_eq!(items[0].width, 240);
            }
        }

        // Hover only reaches the row under the pointer.
        let two_rows = TabBarSpec {
            rows: 2,
            ..TabBarSpec::from(120)
        };
        let rest = build(two_rows, None, 4);
        let hover = build(two_rows, Some((70, 1)), 4);
        assert_eq!(rest.lines()[0], hover.lines()[0]);
        assert_ne!(rest.lines()[1], hover.lines()[1]);
        Ok(())
    }
}
