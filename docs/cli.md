# CLI Reference

Run `tanku` in your terminal to see all available commands.

## tanku ai

Open the AI settings panel inside Tanku. Configure external coding tools (Claude Code, Codex, Gemini CLI, Copilot CLI, Kimi Code, etc.) and Tanku Assistant.

```bash
tanku ai
```

## tanku chat

Start Tanku's standalone AI chat from any shell. This is a discoverable alias for the bundled `k` helper, so it works even when `k` is not on your PATH.

```bash
tanku chat                 # open interactive chat
tanku chat "explain this"  # one-shot prompt
```

The chat uses `~/.config/tanku/assistant.toml`, shares the same conversation and memory files as the `Cmd + L` overlay, and supports `/new`, `/resume`, `/clear`, `/status`, `/memory`, and `/exit` in interactive mode.

## tanku config

Open the Tanku configuration TUI for common settings and Lua overrides. It creates `~/.config/tanku/tanku.lua` if it is missing. Inside Tanku, `Cmd + ,` opens the same screen.

```bash
tanku config
```

## tanku doctor

Check the Tanku app bundle, PATH entries, and zsh or fish shell integration. Use this first if something feels broken.

Every run also writes a diagnostic bundle to `~/.local/share/tanku/diagnostics/Tanku-Diagnose.zip`: the report, logs, recent crash reports, a short sample of a running Tanku, and any GUI stalls Tanku recorded on its own. Home paths, the host name, MAC addresses, serial numbers and credential-looking values are replaced first, `assistant.toml` is never read, and nothing leaves your Mac. Attach the zip when you report an issue. If Tanku itself is frozen, run `tanku doctor` from Terminal.app.

```bash
tanku doctor
tanku doctor --shell fish       # check fish even when $SHELL points to zsh
tanku doctor --shell fish --fix # repair the selected integration
```

## tanku update

Check for and install the latest Tanku release.

```bash
tanku update
```

## tanku reset

Remove Tanku-managed shell and tmux integration, Tanku-managed git delta defaults, selected Tanku state, and managed theme blocks in `~/.config/tanku/tanku.lua`. It also deletes Tanku AI memory (`soul/` and `ai_chat_memory.md`), the AI chat onboarding flag, and the `backups/` folder in `~/.config/tanku`. User-authored Lua outside managed blocks is preserved. Use with caution and run `tanku init` again if you want shell integration back.

```bash
tanku reset
tanku reset --shell fish # use fish for restart and restore guidance
```

## tanku remote

Use this Mac's terminals from a browser on another device, through Tanku's relay. Remote access is off until you turn it on.

```bash
tanku remote               # turn remote access on (asks first) and print a pairing link
tanku remote devices       # list paired browsers
tanku remote revoke <id>   # unpair a browser; its open sessions end within seconds
tanku remote off           # turn remote access off
tanku remote --reset       # new identity, every browser unpaired
```

It works in a browser on another computer or a phone, where tabs sit in a side drawer that shows each agent's topic and status. Open the link in the browser you want to pair, check that the browser and `tanku remote` show the same six-digit code, and press Enter in the terminal to allow it, or Ctrl+C to refuse. Someone who gets hold of the link cannot pair without that Enter. A link works once, for 10 minutes, so run `tanku remote` again for each device. After pairing, bookmark the page: the browser keeps its own key and comes back without a new link. What you type and see is encrypted between the browser and Tanku, and the relay only forwards it. Tanku posts a notification when a paired browser returns after a while. `tanku doctor` shows whether Tanku is connected to the relay.

## tanku init

Set up Tanku's shell integration for zsh or fish. When both shells are installed, an interactive run asks which one to configure. Use `--shell` to make the choice explicit in scripts or when `$SHELL` does not match your daily shell. Also installs optional CLI tools (Starship, Delta, Lazygit, Yazi) via Homebrew.

```bash
tanku init
tanku init --shell fish
tanku init --shell zsh --update-only
```

If the `tanku` command goes missing from your shell, restore it with:

```bash
/Applications/Tanku.app/Contents/MacOS/tanku init --update-only
exec zsh -l
```

## tanku cli

Interact with the Tanku multiplexer from scripts and external tools.

```bash
tanku cli split-pane                          # split current pane
tanku cli split-pane -- bash -c "echo hello"  # split and run a command
tanku cli --help                              # list all subcommands
tanku cli split-pane --help                   # help for a specific subcommand
```

Useful for integrating Tanku with AI tools or shell scripts that need to open panes or tabs programmatically.

`wait` and `events` read the state Claude Code and Codex report over OSC 7501 (`working`, `blocked`, `done`, `error`, `idle`), which `list --format json` shows as `program_status`:

```bash
tanku cli wait --pane-id 5 --for done,blocked --next --timeout 20m   # until that agent finishes or needs you
tanku cli events --for blocked                                       # a line each time a pane starts waiting on you
tanku cli handoff --timeout 15m -- gh auth login                     # open a tab for interactive login, return its exit code and focus back
tanku cli handoff --type-only -- 'sudo make install'                 # type into a new tab without pressing Enter
tanku cli get-text --pane-id 5 --last-command --json                 # last command's output and OSC 133 exit code
```

`handoff` exits with the command's own code, 124 when `--timeout` passes first, and 130 when the tab is closed early or the command is interrupted with Ctrl+C. Run from outside Tanku it opens the tab in a new window. `--type-only` refuses text holding a newline or another control character, since that would press Enter.

The [tanku skill](../skills/tanku/SKILL.md) teaches a coding agent to use these commands, including handing you a command that needs your password or login in a new tab. Install it for Claude Code, Codex and other agents:

```bash
npx skills add tw93/Kaku --skill tanku
```

Or for Claude Code alone:

```bash
mkdir -p ~/.claude/skills/tanku
curl -fsSL https://raw.githubusercontent.com/tw93/Kaku/main/skills/tanku/SKILL.md -o ~/.claude/skills/tanku/SKILL.md
```
