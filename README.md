# Quill: a fast Telegram client for macOS, Windows and Linux

[![CI](https://github.com/shinycake/quill/actions/workflows/ci.yml/badge.svg)](https://github.com/shinycake/quill/actions/workflows/ci.yml)
![Rust 1.100](https://img.shields.io/badge/rust-1.100-orange)
![License: MIT](https://img.shields.io/badge/license-MIT-green)

<a href="https://shinycake.github.io/quill/#compatibility"><picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://shinycake.github.io/quill/data/tdlib-compat-dark.svg">
  <img src="https://shinycake.github.io/quill/data/tdlib-compat-light.svg" width="820" alt="Quill's TDLib compatibility, measured from its code: the pinned TDLib version and MTProto layer, and how many of TDLib's client methods Quill uses in each area">
</picture></a>

Quill is a free, open-source Telegram desktop client written from scratch in Rust. You sign in with your normal Telegram account and get your real chats, groups, channels and calls. It talks to Telegram through [TDLib](https://core.telegram.org/tdlib), Telegram's own client library, and draws its whole interface on the GPU with [GPUI](https://www.gpui.rs), the UI framework from the Zed editor. There's no browser engine or web view inside.

On the same Mac, Quill used about a third of Telegram Desktop's memory and put its window on screen about four times faster on a warm launch ([numbers below](#how-it-compares-with-telegram-desktop)).

**Website and install:** [shinycake.github.io/quill](https://shinycake.github.io/quill/)

If you like Quill, starring the repository helps more people find it. At 50 stars it can be listed in awesome-rust; Homebrew's main cask list accepts a community submission at 75 stars and a maintainer self-submission at 225 stars, so `brew install` works without the tap.

> [!WARNING]
> Quill is an independent project. It isn't affiliated with, endorsed by, or sponsored by Telegram (Telegram FZ-LLC or Telegram Messenger Inc.). "Telegram" is a trademark of its owner, and Quill uses the name only to say which service it works with.
>
> Quill is early, experimental software. It is made and tested day to day on a Mac; the Windows and Linux builds pass automated tests but have had little use on real computers so far. Use it at your own risk. It comes with no warranty, as the [MIT license](LICENSE) states, and the maintainers are not responsible for lost data, account restrictions or bans, missed messages, or any other damage. Keep an official Telegram app installed.

<p align="center"><img src="docs/screenshots/demo.gif" width="880" alt="A short recording of Quill opening chats and typing a reply in the dark theme"/></p>

<table>
  <tr>
    <td><img src="site/img/shot-chat-dark.webp" alt="Quill showing a group chat in the dark theme, with the chat list, a link preview and replies"/></td>
    <td><img src="site/img/shot-channel-light.webp" alt="Quill showing a photography channel in the light theme, with photo posts, reactions and view counts"/></td>
  </tr>
  <tr>
    <td><img src="site/img/shot-reactions-light.webp" alt="Quill's reaction picker above a message's context menu"/></td>
    <td><img src="site/img/shot-viewer-dark.webp" alt="Quill's fullscreen media viewer with zoom, forward and download actions"/></td>
  </tr>
</table>

Captured from a real Quill window signed in to a demo account.

## Install

On a Mac (macOS 14 or later, Apple Silicon), paste this into Terminal:

```sh
curl -fsSL https://raw.githubusercontent.com/shinycake/quill/main/scripts/macos-install.sh | bash
```

On Windows (10 or later, x64), paste this into PowerShell:

```powershell
irm https://raw.githubusercontent.com/shinycake/quill/main/scripts/windows-install.ps1 | iex
```

On Linux (x86_64 or arm64, glibc), paste this into a terminal:

```sh
curl -fsSL https://raw.githubusercontent.com/shinycake/quill/main/scripts/linux-web-install.sh | bash
```

Each script downloads the latest release from [GitHub Releases](https://github.com/shinycake/quill/releases) and checks it against the release's SHA-256 checksums. If the file doesn't match, the script stops and installs nothing. None of them needs administrator rights. Run the same command again to update.

Quill for Mac is signed with a Developer ID and notarized by Apple, so it opens without a warning however you download it. A Mac copy installed before 3 November 2026 can't update to the notarized version by itself: install it once with the command above, and updates work as usual after that. The Windows build isn't signed with a paid certificate yet, so a zip downloaded in a browser asks once on first launch: click More info, then Run anyway. Files the script downloads aren't marked for that check, so they open without a warning. The [website](https://shinycake.github.io/quill/#install) walks through it step by step.

Prefer a package manager? On a Mac, `brew install --cask shinycake/tap/quill-app`. On Windows, `choco install quill` from Chocolatey. On Linux, `flatpak install --user https://shinycake.github.io/quill/flatpak/quill.flatpakref` installs from Quill's own Flatpak repository.

## Features

- **Messages:** bold, italic, code, spoilers, quotes and links. Replies and quote-replies, forwarding, scheduled and silent messages, cloud drafts, search inside a chat, a full-pane pinned messages view, reactions and polls.
- **Media:** photos, videos, albums, GIFs and stickers. Voice and video messages recorded in the app, with transcription. A fullscreen media viewer, an audio player bar, link previews and a downloads list.
- **HDR photos:** a photo sent as a file is shown in high dynamic range, with an HDR tag in the chat and the viewer. On a Mac with an XDR or HDR screen this covers iPhone HEIC with a gain map, and AVIF or HEIC in PQ or HLG. On Windows with HDR turned on, it covers Ultra HDR and gain-map JPEG from Android phones, and HDR JPEG XL.
- **Calls:** one-to-one audio and video calls with screen sharing, and group voice and video chats. Group calls use Opus 1.6.1 with DRED, which rebuilds short gaps left by lost packets from redundancy that later packets carry.
- **Newsfeed:** Telegram's channel feed, with For You and Channels tabs and interest categories. A Navigator sidebar takes the chat list's place, with post search, your folders as feeds and the channels in the feed. Posts show Collapsed or Expanded, and Quill remembers which.
- **Groups, channels and communities:** admin tools, invite links, join requests, forum topics, comments, and statistics with growth charts. Communities, with their administrators and banned members.
- **Bots:** keyboards, inline results, games and mini apps. Message widgets and bot profile widgets stay off until you turn them on in Privacy and Security, because a widget is a program the bot sends.
- **Privacy and accounts:** secret chats, a local passcode lock, active-session management, two-step verification and a spam bar for chats from strangers. Sign in with a phone code, a QR code or a password, and switch between several accounts.
- **Your setup:** the Classic layout or the Floating one, with rounded cards over the chat wallpaper; Compact mode; and Glass effects (experimental, so far tried on real hardware only on a Mac). Light and dark themes with automatic night mode, accent colors, chat wallpapers, text size, and bubble or plain message layouts. `tg://` and `t.me` links, a tray menu and unread badges.

[STATUS.md](STATUS.md) lists every feature one by one, and the [progress dashboard](https://shinycake.github.io/quill-dashboard) charts it over time. The [compatibility page](https://shinycake.github.io/quill/#compatibility) shows, area by area, which TDLib methods Quill uses, which it doesn't yet, and what it leaves out on purpose: the TON wallet and TON Connect, and the API that only bots can call.

## How it compares with Telegram Desktop

Both apps ran on the same Mac, signed in to the same Telegram account, each with its own local cache.

| Measurement | Quill compared with Telegram Desktop |
| --- | --- |
| Memory a minute after launch | About a third as much |
| Memory after opening five chats | About 40% as much |
| Window on screen, warm launch | About 4× faster |
| Window on screen, cold launch | About 2× faster |

The machine was an Apple M1 Pro with 16 GB running macOS 27.0.1.

- **Memory:** physical footprint from macOS `footprint`, which includes GPU memory. Each comparison uses the median of three runs per app. Measured on 8 October 2026 against Telegram Desktop 7.2.9.
- **Launch:** the time until the window is on screen. A cold launch empties the file cache first. Measured on 18 October 2026 against Telegram Desktop 7.3.1.

Windows and Linux haven't been measured yet.

## Privacy

Quill runs on your computer and keeps its data there. The local database is encrypted with a key held in the macOS keychain, Windows DPAPI, or a private file on Linux and the *BSDs (FreeBSD, OpenBSD, NetBSD, DragonFly). Quill has no server of its own and no analytics. Besides Telegram, it only contacts GitHub to check for updates, and you can turn that off in Settings.

## Use Quill with an AI agent

Agent access lets an AI agent on your computer, such as Claude Code, Codex, Claude Desktop or Cursor, use your Telegram account through the Quill that is already running. It's off by default, and while it's off the only trace is one switch in Settings > Advanced. Turn it on in Settings > Advanced > Agent access. That page shows setup commands with the path of your installed Quill, a setup prompt you can paste into any agent, and a Terminal command row that installs the `quill` command. The lines below assume Quill is where the one-line installer puts it. On a Mac where /Applications isn't writable, the installer uses ~/Applications instead.

**First, install the `quill` command** so a terminal can find it. Without it, `quill agent --help` says "command not found", because Quill's executable lives inside its app folder. Click Install under Settings > Agent access > Terminal command, or run the first line for your system below. On macOS it adds a link at `/usr/local/bin/quill` and asks for your password (Homebrew installs already have it). On Windows (experimental) it adds Quill's folder to your PATH for `quill-cli`, and the setup installer does that too. On Linux (experimental) the one-line installer already puts `quill` on your PATH. Then open a new terminal and run `quill agent --help` (`quill-cli agent --help` on Windows).

macOS (Terminal):

```sh
/Applications/Quill.app/Contents/MacOS/quill agent install-command                     # the quill command, first
claude mcp add --scope user quill -- /Applications/Quill.app/Contents/MacOS/quill mcp   # Claude Code
codex mcp add quill -- /Applications/Quill.app/Contents/MacOS/quill mcp                 # Codex
/Applications/Quill.app/Contents/MacOS/quill agent connect claude-desktop --yes         # or cursor
/Applications/Quill.app/Contents/MacOS/quill agent install-skill                        # Quill skill for Claude Code
```

Windows (PowerShell, experimental):

```powershell
& "$env:LOCALAPPDATA\Programs\Quill\quill-cli.exe" agent install-command              # quill-cli on PATH, first
claude mcp add --scope user quill -- "$env:LOCALAPPDATA\Programs\Quill\quill.exe" mcp   # Claude Code
codex mcp add quill -- "$env:LOCALAPPDATA\Programs\Quill\quill.exe" mcp                 # Codex
& "$env:LOCALAPPDATA\Programs\Quill\quill-cli.exe" agent connect claude-desktop --yes   # or cursor
& "$env:LOCALAPPDATA\Programs\Quill\quill-cli.exe" agent install-skill                  # Quill skill for Claude Code
```

Linux (experimental):

```sh
claude mcp add --scope user quill -- ~/.local/bin/quill mcp   # Claude Code
codex mcp add quill -- ~/.local/bin/quill mcp                 # Codex
~/.local/bin/quill agent connect claude-desktop --yes         # or cursor; Claude Desktop has no official Linux build
~/.local/bin/quill agent install-skill                        # Quill skill for Claude Code
```

`agent connect` merges Quill into the app's MCP config after a backup. Any other MCP app can run Quill as a stdio server: the executable, with the argument `mcp`. Scripts and agents that don't speak MCP use the same tools from the command line: `quill agent status`, `quill agent read --chat saved`, `quill agent send --chat @some_bot --text /start`, or `quill agent call <tool> --json '{…}'` for any tool. `quill agent --help` lists every command and exit code. On Windows, run these with `quill-cli` instead of `quill.exe`. `quill.exe` is a windowed program, so a terminal doesn't wait for it or get its exit code, and `quill-cli.exe` does both.

Agents can read the chats you grant (by default Saved Messages, bots and your own channels), search them, send and edit messages, react, and manage drafts and folders. They can also make raw TDLib calls under the same grants and, if you turn on a second switch, click and type in Quill's window. Quill asks you before an agent goes outside its grants. Every send shows in an activity log, can wait for your click, and is paced to stay inside Telegram's limits.

Some limits hold whatever the agent asks. Quill never sends your data to an AI service itself; the agent you run asks Quill for it. There's no network listener, only a local socket with a per-launch token. Read receipts, online status and typing are never hidden, there's no bulk export, and Telegram's terms don't allow training AI models on your chats. The [agent guide](src/agent/guide.md) has the tools, recipes and errors.

## Build from source

[docs/build.md](docs/build.md) covers each platform and the packaging scripts. The short version:

```bash
cargo test --no-default-features
cargo run --features ui          # live connect with your Telegram credentials + tdjson
cargo run --no-default-features -- --connect-smoke   # headless WaitPhoneNumber gate
```

Without credentials, `cargo run --features ui` opens a synthetic demo chat. To sign in to a real account from your own build, get an API ID and hash from [my.telegram.org](https://my.telegram.org) and build TDLib with `scripts/build-tdlib.sh`. Then set `TELEGRAM_API_ID` and `TELEGRAM_API_HASH` in the environment or in a gitignored `quill.local.env` file, and point `QUILL_TDJSON_PATH` at the library. [docs/credentials.md](docs/credentials.md) has the details. Don't reuse another app's API ID: Telegram's [API terms](https://core.telegram.org/api/terms) require every app to have its own. Release packages already include Quill's own.

On Linux, building the UI also needs the GTK 3 and ALSA development packages (`libgtk-3-dev` and `libasound2-dev` on Debian and Ubuntu).

Toolchain: Rust 1.100.1, pinned in `rust-toolchain.toml` (also the minimum supported version). UI: gpui-kit 1.0.0 on the standalone gpui 0.3.0 crates. TDLib: 1.8.72 (commit `ba53e6ae`, MTProto layer 236), pinned in `src/pins.rs`.

## Questions

**Is Quill an official Telegram app?** No. It's an independent open-source client that uses the public Telegram API under Telegram's [API Terms of Service](https://core.telegram.org/api/terms).

**Can my account get banned for using it?** Quill follows Telegram's rules for third-party apps as closely as it can, but Telegram decides what it allows and nobody can promise anything. Keep an official app installed.

**Is it free?** Yes. Quill is free software under the MIT license.

**Which systems does it run on?** macOS 14 or later on Apple Silicon, Windows 10 or later on x64, and Linux on x86_64 or arm64 with glibc, a Vulkan driver and GTK 3.

## License

Quill is released under the [MIT License](LICENSE). The packages also contain third-party components under their own licenses, among them TDLib (BSL-1.0), OpenSSL (Apache-2.0), FFmpeg (LGPL-2.1 or later, Linux and Windows only), Telegram's tgcalls call engine (LGPL-3.0) and the ThorVG sticker renderer (MIT). [THIRD_PARTY.md](THIRD_PARTY.md) lists every component. The license texts are in [licenses/](licenses), and the licenses of the Rust crates are in [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md). In the app, Settings → Appearance → About Quill → Open-source licenses opens the same list.

## Contributing

Pull requests are welcome. Before you open one, run the checks from the Linux CI job:

```bash
cargo fmt --all -- --check
cargo clippy --no-default-features --all-targets -- -D warnings
cargo test --no-default-features
```

Feature PRs don't edit `STATUS.md` or `DECISIONS.md`. List the checklist items you finished in `parity-fragments/<slice-id>.txt` and write your notes in `docs/decisions/<slice-id>.md`; the merge pipeline updates [STATUS.md](STATUS.md) after the merge. Older decisions, pins and blockers are archived in [DECISIONS.md](DECISIONS.md). Never commit API credentials.
