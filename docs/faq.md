# FAQ

## Is there a Windows or Linux version?

Not currently, Tanku is macOS-only.

## How is Tanku different from iTerm2, Warp, Ghostty, or WezTerm?

Tanku is a WezTerm-based Mac terminal with fonts, themes, tabs, panes, and shell tools already set, plus an optional assistant that uses the AI service you configure. See the comparison on the website: https://kaku.fun/compare

## Can I use a transparent window?

Yes. Add these lines below `-- User overrides:` in `~/.config/tanku/tanku.lua`, which already loads the bundled defaults into `config` and returns it:

```lua
config.window_background_opacity = 0.92
config.macos_window_background_blur = 20  -- optional blur, 0–100
```

## How do I turn off copy on select?

```lua
config.copy_on_select = false
```

## How do I customize keybindings?

Append to `config.keys`, do not replace it, as shown in [keybindings.md](keybindings.md#custom-keybindings). [configuration.md](configuration.md#custom-keybindings) has more examples.

## Can I control working directory inheritance?

Yes, individually for windows, tabs, and splits:

```lua
config.window_inherit_working_directory = true
config.tab_inherit_working_directory = true
config.split_pane_inherit_working_directory = true
```

All are enabled by default.

## How do I disable Tanku Assistant?

Run `tanku ai`, open Tanku Assistant settings, and set Enabled to Off. Or edit `~/.config/tanku/assistant.toml` directly:

```toml
enabled = false
```

## How do I use a custom LLM provider?

Run `tanku ai`, keep Auth Type set to `api_key`, and enter your Base URL, API Key, Simple Model, and Deep Model manually. Choose **API Mode** `chat_completions` for `/v1/chat/completions`, or `responses` for `/v1/responses`. If the Responses provider supports hosted search, set **Native Web Search** to On; no separate search provider or search API key is required.

## How do I restore default config?

Run `tanku reset`. It removes Tanku-managed integration and state, including Tanku AI memory and the `backups/` folder, while user-authored Lua outside managed blocks is preserved; see [cli.md](cli.md#tanku-reset) for the full list. Run `tanku init` again if you want shell integration back.

## The `tanku` command is missing. How do I recover it?

```bash
/Applications/Tanku.app/Contents/MacOS/tanku init --update-only
exec zsh -l
```

Then run `tanku doctor` to verify everything is healthy.

## How do I use Tanku's CLI from scripts?

```bash
tanku cli split-pane
tanku cli split-pane -- bash -c "echo hello"
tanku cli --help
```

See [cli.md](cli.md) for full reference.

## How do I enable the scrollbar?

Open `tanku config` and toggle the scrollbar option, or add to `~/.config/tanku/tanku.lua`:

```lua
config.enable_scroll_bar = true
```

## How do I scroll inside nano, vim, or another full-screen terminal app?

Enable alternate-screen wheel forwarding:

```lua
config.alternate_screen_wheel_scrolls_terminal = true
```

## How do I change the font? My font change isn't taking effect.

Font changes require explicitly setting `config.font` in your config:

```lua
config.font = wezterm.font('Your Font Name')
```

Note: Tanku's theme-aware font weight system only applies to the default JetBrains Mono stack. Once you set a custom font, Tanku will no longer override its weight automatically.

## My `window_padding` change isn't working.

`window_padding` takes a number or a string with a unit. Plain numbers are pixels, so `24` and `'24px'` mean the same thing, and the other units are `'pt'`, `'%'`, and `'cell'`:

```lua
config.window_padding = { left = '24px', right = '24px', top = '40px', bottom = '20px' }
```

## The screen jumps to the top while Claude Code is generating output.

Since V0.12.1 the viewport no longer jumps to the top during streaming output. If you scroll up mid-stream, pressing the down arrow or scrolling back down returns you to the current output.

## Cmd+Shift+Y sends a local path when inside an SSH session.

The yazi remote-files feature (`Cmd+Shift+R`) is designed for SSH sessions and mounts the remote filesystem via sshfs. `Cmd+Shift+Y` is for local yazi. Use `Cmd+Shift+R` when you are inside an SSH pane.

## How do I paste a screenshot into Claude Code over SSH?

When `ssh` is the program running in the pane, `Cmd+V` with an image on the clipboard copies it to `/tmp` on the remote host with `scp` and pastes that path, which Claude Code and Codex attach as an image. The copy reuses the options `ssh` was started with and your `~/.ssh/config`, and it cannot ask for a password, so it needs key or agent login, or a `ControlMaster` connection to share. If the copy fails, a toast shows why and the pane gets `Ctrl+V` as before. It does not apply when `ssh` runs inside a local tmux or through mosh, or when `~/.ssh/config` gives the host a `RemoteCommand`.

Tanku only sees the first `ssh`. If you go on from that shell to another host, a container or another user (`ssh inner`, `docker exec`, `sudo -i`), the image still lands on the first host and the pasted path does not exist where you are. The copy runs with Tanku's environment, so an `SSH_AUTH_SOCK` exported in `.zshrc` does not reach it; point `IdentityAgent` in `~/.ssh/config` at that agent instead. The copies stay in the remote `/tmp`, readable only by your user, until the system clears it.

## Tanku's prompt shows up in other terminals, or is missing from them.

Tanku's shell integration is loaded by every zsh and fish, but the Starship prompt and Smart Tab only start inside Tanku, including tmux sessions started from Tanku. Other terminals keep whatever prompt you already had.

If you use Tanku's Starship as your one prompt everywhere, add this before the Tanku line in your `.zshrc` (`set -gx TANKU_PROMPT_EVERYWHERE 1` in `config.fish`):

```sh
export TANKU_PROMPT_EVERYWHERE=1
```

Smart Tab stays Tanku-only; `TANKU_SMART_TAB_DISABLE=1` turns it off.

## The `y` shell wrapper doesn't sync my directory on exit.

Make sure the Tanku fish/zsh shell integration is sourced. Check with `tanku doctor`. The `y` wrapper requires the shell init to be loaded. A bare `yazi` call will not sync the directory.

## How do I install or update Tanku with Homebrew?

Install the official cask:

```bash
brew install --cask tanku
```

Homebrew-managed installs update with `brew upgrade --cask tanku`, or with `tanku update` (it detects the cask).

If you still have the older tap `tw93/tap/kakuku`, keep upgrading that tap, or move to the official cask:

```bash
brew uninstall --cask tw93/tap/kakuku
brew install --cask tanku
```

## Claude Code or Codex notifications don't appear.

First check that macOS allows them: choose Tanku > Notification Settings... and turn on Allow Notifications. macOS never asks again after a denial, so when a notification gets dropped for this reason Tanku tells you the next time you switch back to it.

Claude Code 2.1.295 and later tell Tanku whether they are working, waiting on you or done through the program status protocol (OSC 7501), and Tanku turns waiting, done and errors into a notification and the tab's attention dot with no setting needed. Check with `claude --version`, and leave `preferredNotifChannel` at its default `auto`, since `ghostty` there makes Claude Code post a second notification of its own. Older versions only notify terminals they recognize and send nothing to Tanku, so on those set this in `~/.claude/settings.json`:

```json
{ "preferredNotifChannel": "ghostty" }
```

Codex works without changes. Codex 0.163 and later report their state over OSC 7501 as Claude Code does; older versions ring the terminal bell, which Tanku also turns into a notification. To see Codex's own message instead of a generic one, add this to `~/.codex/config.toml`:

```toml
[tui]
notification_method = "osc9"
```

Notifications appear while Tanku is in the background, not for the pane you are looking at.

## How do I change the global hotkey?

`Cmd + Opt + Ctrl + K` shows or hides Tanku from any app. It follows your current keyboard layout, so on Colemak or Dvorak it is whichever key types K. To pick another combination, change Global Hotkey in `tanku config`, or set it in Lua:

```lua
config.macos_global_hotkey = { key = 'j', mods = 'CMD|OPT|CTRL' }
```

By default (`macos_global_hotkey_mode = 'Drawer'`), the hotkey creates a dedicated terminal session on first use, then shows or hides that same session. Ordinary windows and their running tasks are not moved or hidden. The top-down drawer starts at the screen's top edge, covers the menu bar, and spans the display width and one third of its height. It has no native title bar, traffic-light buttons, or window-rounded corners. Opening Tanku from the Dock opens ordinary windows, not the drawer. The drawer is not restored as an ordinary window after restarting Tanku, and its geometry does not overwrite ordinary window geometry. Use `macos_global_hotkey_mode = 'Ordinary'` to toggle the selected ordinary window instead of invoking the dedicated drawer: Tanku selects the key ordinary window, then the main ordinary window, then the first available ordinary window, or creates one if none exists. This mode does not hide the entire application or toggle every window.

To reveal the hotkey window on the display containing the mouse pointer:

```lua
config.macos_global_hotkey_follow_mouse = true
```

This defaults to `false`, preserving AppKit's main-display behavior. The display is chosen each time the hotkey reveals the window; moving the pointer does not move a visible window, and hiding it does not move it to another display. If no display contains the pointer, Tanku falls back to the main display.

### Inherited appearance and drawer overrides

The drawer inherits the ordinary base configuration, including font, theme, opacity, blur, tab bar, scrollbar, and `window_padding`. This is configuration inheritance, not a copy of a particular ordinary window's live session, position, fullscreen state, or font zoom. Ordinary title-bar spacing does not apply to the drawer.

Set only the appearance fields you want to differ:

```lua
config.macos_global_hotkey_appearance = {
  font_size = 16,
  window_background_opacity = 0.85,
  macos_window_background_blur = 28,
  hide_tab_bar_if_only_one_tab = true,
}
```

Supported appearance fields are `font`, `font_rules`, `font_size`, `line_height`, `color_scheme`, `colors`, `window_background_opacity`, `text_background_opacity`, `macos_window_background_blur`, `window_frame`, `enable_tab_bar`, `hide_tab_bar_if_only_one_tab`, `tab_bar_at_bottom`, `use_fancy_tab_bar`, and `enable_scroll_bar`. Omitted fields, or fields set to `nil`, inherit the base configuration. Explicit `false` and `0` are overrides, not inheritance markers. Color overrides preserve unspecified base color fields; font rules and window frames use their usual replacement semantics.

Drawer content padding can be overridden one side at a time. For example, to use compact padding without changing ordinary windows:

```lua
config.macos_global_hotkey_padding = {
  left = '16px', right = '16px', top = '8px', bottom = '8px',
}
```

These values are an example, not separate product defaults. Omitted sides inherit the corresponding `window_padding` side, so `{ top = 0 }` changes only the top. Set `macos_global_hotkey_padding = nil` to restore inheritance. The same units as `window_padding` are supported (`px`, `pt`, `%`, `cell`); percentages are evaluated against the current drawer's full dimensions. Zero disables that side's content padding (an enabled scrollbar still reserves one cell when right padding is zero).

Base configuration reloads update inherited fields, and removing an override restores inheritance. Explicit per-window overrides from `window:set_config_overrides()` take precedence over the drawer appearance layer. Drawer font zoom is stored separately from ordinary-window zoom; an explicit drawer `font_size` takes precedence over saved drawer zoom when the window is created. Changing the configured drawer font size resets its live zoom without changing ordinary-window zoom.

### Drawer behavior

These behaviors have drawer-specific defaults rather than inheriting ordinary-window geometry:

```lua
config.macos_global_hotkey_height_percent = 100 / 3
config.macos_global_hotkey_animation_duration_ms = 200
config.macos_global_hotkey_hide_on_focus_loss = true
-- Inherit macos_fullscreen_extend_behind_notch unless explicitly set:
-- config.macos_global_hotkey_extend_behind_notch = false
```

Height is a percentage of the physical display frame in the range `(0, 100]`. The drawer remains full-width and top-aligned. Animation duration is in milliseconds, from 0 (no animation) to 10000; the macOS Reduce Motion setting always disables animation. Turning off focus-loss hiding pins the drawer until you hide it with the hotkey.

On a notched display, Tanku adds the current display's safe-area height above the content; external displays without a notch get no extra menu-bar clearance. This safe area is separate from configured top padding, including when top is zero. `macos_global_hotkey_extend_behind_notch = false` enables notch clearance independently of ordinary fullscreen windows; `true` disables it. When omitted, it inherits `macos_fullscreen_extend_behind_notch`. Moving the drawer to another display or unplugging it recalculates the safe area. None of these settings changes the system menu bar or display configuration.

## QR codes and terminal graphics look vertically stretched.

Tanku's default `line_height = 1.28` favors comfortable text spacing. Terminal graphics built from characters, such as QR codes, `neofetch` logos, and TUI bar charts, scale with the row height, so they render about 28% taller than in terminals with no extra line spacing. This is a typography trade-off, not a rendering bug: block characters must fill the whole cell so TUI borders and progress bars stay seamless.

If you want near-square graphics, lower the line height in `~/.config/tanku/tanku.lua`:

```lua
config.line_height = 1.1  -- or 1.0 to match terminals without extra spacing
```

Note that no terminal renders half-block QR codes perfectly square: with common monospace fonts the cell is naturally a bit taller than 2:1 even at `line_height = 1.0`.

## Can I use Tanku with tiling window managers (yabai, AeroSpace)?

Tanku is compatible with yabai and AeroSpace. If you see continuous flickering, it is usually caused by the tiling WM fighting with Tanku's fullscreen/resize logic. Disabling Tanku's native fullscreen (`config.native_macos_fullscreen_mode = false`) or excluding Tanku from the tiling WM's managed window list typically resolves it.

## How do I use Tanku through a phone or tablet remote desktop?

Enable **Window > Touch Mode** (also available from the Command Palette). When Touch Mode is active for a window:

- Hold anywhere for about half a second, then lift, to open the menu a right click would (with taller rows for fingers): on a tab you get New Tab, Tab Navigator and Close Tab, and on the terminal you get Copy, Paste, Split and the rest. This works as long as the remote client forwards a held press as a held left button, which UU does. In panes where a program such as vim or tmux takes mouse input, the hold stays with that program.
- Every tab shows a close button, since a finger has no hover, and a tap on the lower part of the last terminal row reaches the bottom tab bar, which is hard to hit with a finger. The tab bar keeps its height and look, and the terminal font and line height do not change.

## Is remote access free?

Yes. I pay for the relay server myself, as a thank-you to everyone who has been building Tanku in the open with me. Your privacy does not rest on trusting that server: what you type and see is encrypted between the browser and Tanku, so the relay only forwards data it cannot read. It is a server that does this one job, so the connection stays quick.

## The remote web page says the Mac is offline, or asks me to pair again.

The page reaches your Mac through Tanku, so the Mac has to be awake with Tanku running and remote access on. On a laptop, keep it plugged in and turn on Prevent automatic sleeping on power adapter when the display is off in System Settings > Battery > Options; on a desktop Mac it is Prevent automatic sleeping when the display is off in System Settings > Energy. Pairing lives in the browser: another browser, a private window or cleared site data needs a new link, which only `tanku remote` on the Mac can make, so pair each device you plan to use before you leave.
