<div align="center">
  <img src="assets/logo.png" alt="Tanku" width="120" />
  <h1>Tanku</h1>
  <p>A Mac terminal with a tab bar you can put on any side.</p>
</div>

Tanku is a fork of [Kaku](https://github.com/tw93/Kaku) by Tw93, which is built on [WezTerm](https://github.com/wez/wezterm) by Wez Furlong. Almost everything here is their work. Tanku changes the tab bar and keeps the rest: themes, shell integration, the AI assistant and full Lua configuration.

## What is different from Kaku

| | |
| :--- | :--- |
| Stretch | Tabs share the whole line and `+` takes the rest |
| Position | Bottom, top, left or right |
| Size | 1 to 3 rows at the top or bottom. On a side, drag the edge for the width and pick tabs of 1 to 3 lines |
| Where | Right-click the tab bar, the View menu, the command palette or Settings. The choice is remembered |
| Tab names | Double-click to rename. Clicking away saves |

Tanku can be installed beside Kaku. It has its own app, `tanku` command, settings in `~/.config/tanku` and saved windows. If Kaku is installed too, the `k` command stays Kaku's.

## Download

[Releases](https://github.com/enf-alan/Tanku/releases) has a disk image for Apple silicon Macs. Drag Tanku to Applications. It is not signed with an Apple certificate, so macOS blocks the first start: open System Settings > Privacy & Security and click Open Anyway. Then run `/Applications/Tanku.app/Contents/MacOS/tanku init` once to set up the shell.

Tanku does not update itself. Check for Updates opens the releases page.

## Build it yourself

You need Rust and the Xcode command line tools:

```bash
PROFILE=release-opt ./scripts/build.sh --app-only --native-arch
```

Then copy `dist/Tanku.app` to Applications and run `/Applications/Tanku.app/Contents/MacOS/tanku init` once to set up the shell.

## Docs

- [Configuration](docs/configuration.md): tab bar, themes, fonts, key bindings
- [Keybindings](docs/keybindings.md)
- [Features](docs/features.md): AI assistant, remote access, Lazygit, Yazi
- [CLI reference](docs/cli.md)
- [FAQ](docs/faq.md)

## Bringing in a newer Kaku

Crate names, the `kaku-gui` binary and `TERM=kaku` keep their Kaku names on purpose, so most upstream changes merge cleanly. [`scripts/rebrand.py`](scripts/rebrand.py) renames the rest and explains the merge.

## License

MIT, see [LICENSE.md](LICENSE.md). Credits for Kaku, WezTerm and the bundled fonts are in [NOTICE.md](NOTICE.md).
