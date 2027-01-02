<p align="center">
  <img src="./crates/winc-app/assets/icon.svg" alt="winc" width="128" />
</p>

<h1 align="center">Winc</h1>

<p align="center">
  A lighter, faster, more comfortable desktop editor.
</p>

<p align="center">
  English | <a href="./README.zh-CN.md">简体中文</a>
</p>

<p align="center">
  <a href="https://winc.si"><img alt="Website" src="https://img.shields.io/badge/Website-winc.si-black" /></a>
  <a href="https://discord.gg/6jd567tUkH"><img alt="Discord" src="https://img.shields.io/badge/Discord-Join-5865f2?logo=discord&logoColor=white" /></a>
  <a href="https://winc.si/sponsor"><img alt="Sponsor" src="https://img.shields.io/badge/Sponsor-%E2%9D%A4-ea4aaa" /></a>
  <a href="https://github.com/DEEIX-AI/cpui"><img alt="Built with CPUI" src="https://img.shields.io/badge/Built%20with-CPUI-6e40c9" /></a>
  <img alt="Rust" src="https://img.shields.io/badge/Rust-2024-b7410e" />
  <img alt="Platforms" src="https://img.shields.io/badge/Platform-Windows%20x64-555" />
</p>

<p align="center">
  <a href="https://github.com/ked33/Winc/actions/workflows/windows-x64-portable.yml"><img alt="Download Winc" src="./.github/assets/download-en.svg" /></a>
</p>

This is [ked33/Winc](https://github.com/ked33/Winc), a Windows x64 portable fork of
[DEEIX-AI/Winc](https://github.com/DEEIX-AI/Winc). Markdown preview tables adapt their column widths
and wrap cell text within the body column; tables with too many columns scroll internally without
extending into the document margins. A tab's Pin Tab / Unpin Tab action can be assigned a custom
shortcut through the `Pin or Unpin Tab` command in Settings → Keyboard Shortcuts; it toggles the
active tab's pinned state.
On Windows, missing characters fall back to installed system fonts through DirectWrite after the
selected fonts have been tried. This adds glyph coverage; it does not replace the text shaping engine.

Sidebar visibility, outline expansion, and divider positions survive restarts. In the Markdown outline,
click a heading to align it with the top of the document view, and double-click to expand or collapse
its children. Sidebar headings show only their names. Preview headings show h1–h6 beside the fold
controls in the left margin, using the same color without shifting heading text. Switching local text tabs follows each file’s parent directory;
unchanged directories are reused, and explicit projects and folder groups keep their roots.
Markdown formatting commands are available in the context menu’s Format submenu, without a floating
selection toolbar. Editable preview keeps inline formatting markers hidden and omits the source-line
gutter; code-block line numbers remain configurable. In the Markdown preview, Ctrl+C (⌘C on macOS)
copies rendered plain text without Markdown markup; the normal Copy command remains bound to the same
key and still handles source editing and fallback. Settings → General controls quitting after the
last tab closes (enabled by default). Settings → Appearance provides separate layout/list, popup, and
preview animation switches under the master animation switch. Settings → Editor → Cursor also provides
an independent smooth cursor switch and Snappy/Gliding styles, shared by plain text, Markdown source,
and editable Markdown preview. Turning it off preserves the style; existing cursor preferences are
retained. UI animation switches do not affect smooth cursor movement. Settings → Editor → Display
provides Middle-button auto-scroll, enabled by default for plain text, Markdown source and preview.
Hold the middle button and move above or below the starting point to scroll continuously; release to
stop. Turning it off restores middle-button column selection in text. Shift+Alt+left drag remains
available for column selection. The adjacent Middle-button scroll sensitivity setting adjusts speed
from 10% to 300% in steps of 10%; 100% keeps the default speed and the stationary area around the
starting point stays the same. Mouse wheel scroll distance independently adjusts each wheel notch in
plain text, Markdown source and preview from 10% to 300% in steps of 10%. Its default of 100% keeps
the original distance without changing animation duration or middle-button auto-scroll speed.
Settings → Markdown provides an
independent Preview Minimap switch (off by default). It preserves text, code and table outlines from
the existing preview layout, with a fixed line scale and a moving overview for long documents.
The vertical scrollbar sits to its right, matching source mode. Click and drag navigate the document;
narrow windows hide the minimap while keeping the saved preference. Bounded cached summaries avoid
extra image decoding, repeated layout and full-document scans while scrolling. Scrollbars remain
visible whenever their content can scroll, with hover and drag highlighting and no idle hide timer.
Plain text, Markdown source, and preview body text default to size 15. The preview follows the editor
size unless a separate Markdown size is configured. Preview tables use the body text size and adapt
through column sizing and text wrapping, with separators between rows and columns. Their floating
toolbar aligns to the right of the visible table. Settings → Markdown → Floating Outline controls the
preview outline (off by default), independently of the sidebar outline. Table headers stay
visible at the top of the preview until the table scrolls out of view. Undoing or redoing table edits
restores the corresponding cell selection and keeps the table rendered. In Settings → Keyboard Shortcuts,
search for “Markdown Table” to customize inserting rows or columns and deleting rows, columns, or tables.
Pasted clipboard images default to the Markdown file’s `images/` folder and use relative links,
with numbered names to avoid overwriting existing images.

Settings → Markdown → Preview → Slow Offscreen Layout While Interacting, Normal When Idle is off
by default. When enabled, the preview prioritizes visible content while scrolling or typing and
lays out up to 8 offscreen blocks per batch at least 100 ms apart. After a second of inactivity,
each batch gets 4 ms and up to 64 blocks, up from 0.5 ms and 8 blocks. Slow frames increase the
interval in both modes. Individual measurements can exceed the budget. Layout pauses during drags,
IME composition and loss of focus. Images and complex content load on demand. Finding or selecting text
can trigger a full layout. Turning the option off restores the default progressive layout.

Settings → Markdown → Preview → Preview Performance Diagnostics is off by default. When enabled,
it records layout, painting, presentation, UI/background CPU, and image loading/processing timings.
Portable builds write to `data/logs/markdown-preview.log`; turn the switch off after reproducing an issue.
See the [diagnostic guide](MARKDOWN-DIAGNOSTICS.md) for timing boundaries and reproduction steps. (Chinese)

## Overview

winc is a desktop editor built with Rust and [CPUI](https://github.com/DEEIX-AI/cpui), our own UI toolkit. It starts in about a tenth of a second, stays light with large files open, and responds to every keystroke and scroll at once.

Winc is pronounced /wɪŋk/, like *wink*.

A blink takes 100–400 ms; Winc goes from a cold start to its first frame in 95 ms, ready in the wink of an eye.

| Measure | Result |
| --- | --- |
| Cold start to first frame | 95 ms |
| Memory with a 100 MB file open | 35 MB |
| Opening a 3.9 GB file with 41 million lines | 154 ms |
| Keystroke to frame | 1.0 ms |
| Frame time while scrolling | 0.6 ms |

Upstream measurements on macOS; these are not measurements of this Windows fork. Results vary with hardware and system load.

## Features

| Area | Capabilities |
| --- | --- |
| Editing | Multiple cursors, find and replace, split panes, native input methods, smooth scrolling in gigabyte-sized files, interactive color picker, and a Vim mode that also works in previews, the file tree, and Git logs |
| Syntax | Highlighting for common programming, markup, data, and configuration languages, with lightweight go-to-definition and find usages that need no language server |
| LSP | Language Server Protocol support with completions, hover, diagnostics, inlay hints, go-to-definition, find references, call hierarchy, rename, and code actions, using built-in or project-selected servers |
| Formatting | Whole-file formatting through rustfmt, Prettier, Black, Ruff, gofmt, and other external tools |
| Preview | Live-editable Markdown with outline, math, and Mermaid diagrams, plus images, SVG, PDF and LaTeX (macOS and Windows, and PDF on Linux with poppler-utils), Word documents, and spreadsheets, with the source one click away |
| Git | Multi-repository support, worktrees, side-by-side diffs with word-level highlights, all uncommitted changes in one tab, staging area or checkbox commits, hunk staging, push, commit graph with branch tree and working-tree comparison, and blame |
| Project | A file tree, quick open, and project search that follows `.gitignore` and `files.exclude`, in the sidebar or a dialog, with results as a list or a tree |
| Terminal | An integrated terminal with split panes, tab groups, independent light/dark theme, and automatic project Python environments; save run configurations in `.winc/run.json`, or run the current Python or shell script in the terminal |
| Remote | SSH remote: edit, search, format, use Git, and open terminals in folders on Linux, macOS and Windows hosts; on Windows, open folders in WSL distributions |
| Interface | Sixteen built-in light and dark themes, categorized theme color customization, JSON and VS Code theme imports, and a complete interface in English and Simplified Chinese |
| Modules | Git, the terminal, and SSH remote can each be turned off; the start page sets up appearance, theme, language, and modules on first launch |
| Updates | Download new portable builds from this repository's Actions; this fork has no signed in-app update feed |

On touchscreens, tap to press buttons and place the caret, double-tap to select a word, swipe to scroll, drag scrollbars and dividers, and hold for 500 ms to open the context menu. On Windows, the title bar and window edges also respond to touch, with the same snapping as the mouse.

In the source editor, Ctrl-click adds a cursor and Alt-click opens a link or goes to a definition.
On macOS, use Option to add a cursor and Command to navigate. In Markdown preview, Ctrl-click
(Command-click on macOS) follows a link, and clicking an image opens it in a tab.

In a standalone image or SVG tab, use the mouse wheel to zoom around the pointer. Scroll with the
trackpad or drag to pan. In PDF previews, hold Ctrl (⌘ on macOS) while using the wheel to zoom.
Image, SVG, and PDF previews also support pinch to zoom and Ctrl/⌘ with `+`, `-`, and `0`.
Double-click to fit the preview again.

Use **Settings → Appearance** to edit theme colors by category, including the caret, selections,
search matches, syntax, terminal colors, diffs, and badges. Enter `#RRGGBB`, or `#RRGGBBAA` for
transparency (`00` is transparent and `FF` is opaque). Each theme stores its own overrides;
unchanged colors retain the built-in defaults. The Reset button to the right of each HEX field
restores only that color in the selected theme. You can also reset all colors in that theme.
Switching themes updates the color values and previews. Settings import and export include
these overrides.

Alt + mouse-wheel acceleration is available under **Settings → Editor → Display** and is off by
default. Markdown table operation toolbars scroll with the table, while table headers remain sticky.

## Download

To use Pyright for Python in one project, put `{"lsp":{"select":{"python":"pyright-langserver"}}}` in that folder’s `.winc/config.json`. Choose a program name from the language’s configured commands, or from its built-in servers if no commands are configured. To use the server installed in the project’s own environment (`.venv`, `node_modules/.bin`, and similar), use `"environment"` as the value. Winc asks for confirmation before starting the selected server. If the name isn’t recognised, Winc falls back to the default server and shows a warning.

Some language servers return commands for code actions on save. To allow specific commands on manual saves, add their exact names to the server entry in your user settings, for example `{"lsp":{"servers":{"dart":{"commandsOnSave":["dart.edit.fixAll","dart.edit.organizeImports"]}}}}`. Only enable commands you trust. Winc restricts edits requested through the protocol to the saved document, but a command can have other side effects. Project settings cannot grant permission. Auto-save does not run these commands.

Open **Settings › Plugins › Browse** to get the official Winc plugin list. Winc downloads the listed commit from GitHub, verifies the selected plugin’s files, and installs only that plugin. Updates follow the versions in the list.

For manual installation, choose **Add Plugin** and select a Git URL, a folder or a ZIP archive. A repository keeps its plugins in `plugins/<directory>/plugin.json`. You can select the repository, its `plugins/` folder or an individual plugin folder. GitHub source ZIPs are also supported. When a source contains several plugins, choose which ones to install. Plugins installed from a Git URL check for updates on the repository’s default branch. Folder and ZIP installations are updated by installing a new copy.

In `.winc/run.json`, set `"envFile": "../.env"` on a command with `"cwd": "backend"` to load one UTF-8 file from the project root. Paths are relative to the command’s working directory and must stay inside the project. Use one `KEY=VALUE` per line. Quotes, `export` and `#` comments are supported. Winc does not expand variables or execute the file. Explicit `env` values override the file, which overrides inherited variables. Changes to the file require confirmation again. SSH projects do not support `envFile`.

## Platforms

| Platform | Requirements | Package |
| --- | --- | --- |
| Windows | Windows 10 1809 or later, x86_64 | Portable ZIP |

1. Open [Windows x64 portable](https://github.com/ked33/Winc/actions/workflows/windows-x64-portable.yml) and select a `dev` run whose **Build Windows x64 portable** job succeeded.
2. Download the `Winc-<version>-windows-x64-portable` artifact.
3. Extract the downloaded ZIP into a folder and run `winc.exe`; there is no nested archive.

Settings and state stay in the `data` folder beside `winc.exe`. Keep that folder when manually
updating to a newer build; without it, settings and state are stored in the user profile.
This fork does not publish installers or signed automatic updates. Other platforms and installer
packages remain available from [upstream](https://github.com/DEEIX-AI/Winc/releases).

### Upstream Distributions

| Platform | Requirements | Packages |
| --- | --- | --- |
| macOS | macOS 11 or later, Apple silicon or Intel | Disk image, Homebrew |
| Linux | x86_64 or ARM64, glibc 2.28 or later, X11 or Wayland | AppImage, deb, rpm, Arch repository |
| Windows | Windows 10 1809 or later, x86_64 or ARM64 | NSIS, MSI, portable ZIP, winget, Scoop |

Download winc from [winc.si](https://winc.si/downloads); every version is on [GitHub Releases](https://github.com/DEEIX-AI/Winc/releases). winc is developed and tested mainly on macOS.

On macOS, winc is also available through Homebrew, and Homebrew installs update in the app.

```sh
brew install --cask winc
```

On Windows, winc is also available through winget and Scoop. winget installs update in the app; Scoop installs update with `scoop update winc`.

```powershell
winget install DEEIX-AI.Winc
scoop bucket add extras; scoop install extras/winc
```

On Arch Linux and Arch-based distributions such as CachyOS and Omarchy (x86_64), install winc from the official repository; it then updates with `sudo pacman -Syu`.

```bash
sudo pacman -S winc
```

To use the signed winc repository instead, which also serves Arch Linux ARM (aarch64), run this command. It adds the repository ahead of the others so that pacman installs and updates winc from it; running it again reorders an earlier setup.

```bash
curl --proto '=https' --tlsv1.2 -fLO https://winc.si/releases/arch/install-arch.sh && sudo bash install-arch.sh
```

The portable ZIP keeps settings and state in the `data` folder beside `winc.exe`. Without that folder, they are kept in the user profile.

## Command Line

```bash
winc .                  # open the current folder
winc -a .               # add the current folder to the current window
winc file.rs:12:5       # open a file at a line and column
winc file.rs 12 5       # line and column as separate arguments (existing paths take priority)
winc --wait file        # wait until the tab closes, for example as the Git editor
cargo build 2>&1 | winc -   # read standard input
```

The portable ZIP does not modify `PATH`. Add its `bin` directory to your user `PATH` manually to
use `winc` from a terminal.

Upstream macOS launches do not inherit the shell environment; use `winc --new-instance` when needed.

## Cloud Builds and Development

This fork uses GitHub Actions for compilation, tests, and packaging; local work is limited to
source review and static checks. The [workflow](https://github.com/ked33/Winc/actions/workflows/windows-x64-portable.yml) runs on Windows x64 after pushes to
`dev` or `main`, pull requests to those branches, or **Run workflow**. It uses the Rust version in
`rust-toolchain.toml`. Quality checks and the release build run in parallel on separate Windows
runners, each with its own dependency cache. Formatting, Clippy, workspace tests, documentation,
and bundled console-host tests run independently. The portable artifact is uploaded as soon as the
build and packaging succeed; pending or failed quality checks do not block the upload.

The ZIP includes the WSL file watcher. SSH servers are downloaded from the matching upstream
release on demand, verified by size and SHA-256, and cached locally. Enabling SSH also prefetches
the common Linux x86_64 server. This does not enable upstream application updates; the workflow
does not produce Linux or macOS distributions.
The original [release documentation](release/README.md) describes upstream signing and publishing,
not this fork's artifact-only workflow.

Cloud builds use Rust 1.99.1 pinned by `rust-toolchain.toml`; see the [upstream development guide](https://github.com/DEEIX-AI/Winc#development) for other developer commands.

The Windows quality job uses `cargo test --workspace --locked --no-fail-fast` to test the whole workspace.

Portable artifact names include the source commit. Each package contains `build-info.json`; copied
version information and crash logs also identify the commit and Actions run. The manual **Windows
performance baseline** workflow accepts a portable build run ID and measures that executable without
rebuilding it. An optional earlier run ID measures a comparison build on the same runner. Its JSON
report records first-frame startup trials, scrolling, private bytes, working set and a
sampled memory peak for fixed text, Markdown and 24-megapixel JPEG samples. Shared runner results are
for comparing repeated runs, not fixed performance gates; startup trials share operating-system caches.
First-frame timing does not include completion of background image decoding, and memory is sampled
during the first five seconds rather than guaranteed steady state.

The interface is written in Rust. Windows come from winit, and rendering is done on the CPU by [CPUI](https://github.com/DEEIX-AI/cpui)'s renderer, `cpui-render`. On macOS, frames are written directly to an IOSurface.

The workspace is split into crates by responsibility:

| Crate | Responsibility |
| --- | --- |
| `winc-core` | Text, editing, undo, and diffing, independent of the interface |
| `winc-syntax` | Syntax highlighting with limn and support for runtime language definitions |
| `winc-editor` | Editor logic: documents, file tree, search, Git, and formatting |
| `winc-vim` | Vim mode without the interface: key notation, the command table, parsing, and evaluation |
| `winc-backend` | File system access for local paths and for paths on remote hosts |
| `winc-server` | The server process that runs on a remote host and serves file operations over SSH |
| `winc-watch` | Watches folders on the machine that holds them (WSL distributions, remote hosts) |
| `winc-preview` | Previews for images, SVG, Markdown, PDF, Word documents, and spreadsheets |
| `winc-typeset` | Layout for the Markdown preview |
| `winc-pty` | Terminal emulation and the pseudo-terminal helper process |
| `winc-config` | Configuration and state files |
| `winc-i18n` | Interface strings (Fluent bundles) |
| `winc-version` | The product version, read from the `VERSION` file |
| `winc-app` | The application: windows, events, and views |
| `winc` | The executable's entry point, which only calls into `winc-app` |
| `xtask` | Development automation: tests, benchmarks, and packaging |

## Contributing

Open issues and pull requests in [ked33/Winc](https://github.com/ked33/Winc); pull requests target
`dev`. The retained [contribution guide](.github/CONTRIBUTING.md) and
[security policy](.github/SECURITY.md) describe upstream policies; follow them when contributing
to the upstream project.

## Upstream Sponsorship

Winc is free and open source. Thank you to every sponsor: your support goes into developing and maintaining Winc.

- **Individuals:** monthly on Afdian, or once with WeChat Pay
- **Companies:** open to sponsorship and partnerships; please say what you have in mind when you write
- **Infrastructure:** CI runners, servers and other resources

To sponsor as an individual, visit [winc.si/sponsor](https://winc.si/sponsor), or:

<details>
<summary>Afdian and WeChat Pay</summary>
<br>

Afdian: [afdian.com/a/chenyme](https://afdian.com/a/chenyme)

<img src="https://winc.si/sponsor/wechat.jpg" alt="WeChat Pay QR code" width="220">

</details>

For company or infrastructure sponsorship, write to [support@deeix.com](mailto:support@deeix.com) or [chenyme03@gmail.com](mailto:chenyme03@gmail.com).

Windows code signing is provided by [SignPath.io](https://signpath.io), with a certificate by the [SignPath Foundation](https://signpath.org). See our [Code Signing Policy](.github/SECURITY.md#code-signing-policy).

Want to be listed as a sponsor? Email [support@deeix.com](mailto:support@deeix.com) your name, and a message if you like.

## Upstream Contacts

For this fork, use [its issue tracker](https://github.com/ked33/Winc/issues). The following are the
original project's contacts:

- Website: [winc.si](https://winc.si)
- Email: [support@deeix.com](mailto:support@deeix.com)
- Telegram: [t.me/deeix_chat](https://t.me/deeix_chat)
- Discord: [discord.gg/6jd567tUkH](https://discord.gg/6jd567tUkH)
- QQ group: 260867503
- X: [@DEEIX_AI](https://x.com/DEEIX_AI)

<img src="./.github/assets/qq-group.jpg" alt="QR code for QQ group 260867503" width="200" />

## Links

- [CPUI](https://github.com/DEEIX-AI/cpui)
- [Rust](https://www.rust-lang.org)
- [DEEIX AI](https://deeix.com)
- [LINUX DO](https://linux.do)

