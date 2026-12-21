<p align="center"><img src="assets/icons/nex-icon-green-graphite.svg" alt="Nex" width="128"></p>

<h1 align="center">Nex</h1>

<p align="center">
  <b>A cross-platform terminal for macOS, Windows and Linux.</b><br>
  English · <a href="README.zh-CN.md">简体中文</a>
</p>

<table>
  <tr><td colspan="2"><img src="website/public/window-sidebar.webp" alt="Nex: sessions in the sidebar, and a tab split into three panes"></td></tr>
  <tr>
    <td width="50%"><img src="website/public/window-toolbar.webp" alt="The tabs along the top of the window"></td>
    <td width="50%"><img src="website/public/window-compact.webp" alt="Compact panes, edge to edge with thin lines between them"></td>
  </tr>
</table>

Nex is an open-source clone of [Rex](https://www.superlogical.com/rex), built to try out what [NSH](https://nsh.dev) can
do.

## Install

macOS (Apple silicon) and Linux (x86_64):

```sh
curl -fsSL https://huacnlee.github.io/nex/install.sh | sh
```

Windows (x86_64 and arm64), in PowerShell:

```powershell
irm https://huacnlee.github.io/nex/install.ps1 | iex
```

Nex then updates itself.

## Features

- **Your programs keep running** when you close the window. Open Nex again and they are where you left them.
- **Sessions, tabs and splits** to keep each project together.
- **Share sessions with Rex**: `nexd --rex-listen` serves the Rex control API and terminal stream, so the `rex` CLI and Rex app can use Nex sessions.
- **Command Palette** for every action: type a few letters of its name.
- **Agent activity**: see which coding agents are working, waiting for you or done.
- **Themes**: built-in themes (compatible with Rex's `SuperDesignTokens` format), a theme editor, and import for Rex, Ghostty, or iTerm2 themes.
- **Ghostty's terminal engine** inside.

## Plugins

Settings ▸ Plugins installs plugins from the [Rex plugin marketplace](https://rexpluginmarketplace.com/) with one press: DiffDeck, Linear, Jira and Homemade. Nex downloads the plugin from its author's GitHub repository, loads it and opens its settings, where you enter what it needs, such as an API key (kept in the macOS Keychain). Its actions appear in the Command Palette, and each can have a shortcut. The same page updates plugins, turns them off and uninstalls them.

A Rex window opens as a tab in Nex. Plugins that need the `rex` command, Rex's server or floating panes don't work yet, so the page doesn't list them.

To load a plugin of your own, put it in `~/.config/nex/plugins/<name>/init.lua` (on Windows, `%APPDATA%\nex\plugins\`) and turn it on in Settings ▸ Plugins. `~/.config/nex/init.lua` works too, as in Rex.

## Remote access

Clients on your other devices (such as a phone) can show this machine's sessions. Turn it on with this machine's address on a private network, such as its Tailscale address:

```sh
nexd remote enable 100.101.102.103:7878
```

It takes effect when the server starts again (`nexd --stop`; the programs in it end). `nexd remote` shows the address, the remote token and a `nex://connect?...` link that sets a client up. The connection is not encrypted: listen only on a private network, never on a public interface. `nexd remote reset-token` refuses the token given out so far, at once; `nexd remote disable` turns it off.

## Shortcuts

| Action | macOS | Windows / Linux |
|---|---|---|
| Command Palette | ⇧⌘P | Ctrl+Shift+P |
| New tab | ⌘T | Ctrl+Shift+T |
| Split right / down | ⌘D / ⇧⌘D | Ctrl+Shift+D / Ctrl+Shift+E |
| Zoom pane | ⇧⌘Enter | Ctrl+Shift+Z |
| Change session | ⌘K | Ctrl+Shift+K |
| Find | ⌘F | Ctrl+Shift+F |

See and change all of them in Settings → Shortcuts, where you can also choose the [Omarchy](https://omarchy.org) keymap
(the default on Linux).

## Privacy

Nex counts, anonymously, which of its screens are opened and a few actions such as splitting a pane, with its version and
your system's. It never sends what is in a terminal, nor names or paths. Turn it off in Settings → General → Share
anonymous usage.

## Uninstall

macOS and Linux:

```sh
curl -fsSL https://huacnlee.github.io/nex/install.sh | sh -s -- --uninstall
```

Windows:

```powershell
& ([scriptblock]::Create((irm https://huacnlee.github.io/nex/install.ps1))) -Uninstall
```

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## Credits

[Native Shell](https://nsh.dev), [Ghostty](https://ghostty.org)'s libghostty-vt, [Lucide](https://lucide.dev) icons, [earshot](https://github.com/Leonxlnx/earshot) sounds, and
the design and theme palettes of [Rex](https://www.superlogical.com/rex).

The built-in Rex theme palettes and `--super-*` design token definitions (`src/state/rex-themes.json`) are Copyright © Superlogical; see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

Nex is an independent project, not affiliated with, endorsed by or supported by Superlogical or the authors of Rex.
