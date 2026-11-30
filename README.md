<p align="center"><img src="assets/icon-256.png" width="112" alt="ByteRush logo"></p>

<h1 align="center">ByteRush</h1>
<p align="center">A fast multi-connection download manager for the desktop, with an animated interface and a companion browser extension.</p>

ByteRush is written in Rust. Its feature set follows [AB Download Manager](https://github.com/amir1376/ab-download-manager), with its own design. Built with **egui/eframe** (GUI) and **tokio** + **reqwest** (networking, rustls TLS).

**[Download for Windows](https://github.com/smirsyad/byterush/releases/latest)** (installer or portable zip, Windows 10 and 11, x64).

## Screenshots

<p align="center"><img src="docs/screenshots/main-dark.png" alt="ByteRush main window in the dark Graphite theme: three downloads running with their progress, speed and time left, plus paused, failed and finished downloads. The details panel shows the selected download's live speed graph and connection map." width="100%"></p>

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/new-download.png" alt="New download dialog: ByteRush checked the link's name, size (3.19 GB) and resume support, and will save the video into the Video folder."></td>
    <td width="50%"><img src="docs/screenshots/main-light.png" alt="Main window in the light Daylight theme, with a download almost finished; its connection map shows the parts split across 20 connections."></td>
  </tr>
  <tr>
    <td align="center">Links are checked before you start (name, size, resume support)</td>
    <td align="center">8 themes, light and dark; here Daylight</td>
  </tr>
</table>

## Brand

The logo is a download arrow falling fast, with speed streaks, landing on a tray, on a violet → blue → cyan gradient (`#8B5CFF → #5B7CFF → #17C3F2`).

- Source: [assets/icon.svg](assets/icon.svg)
- Inside the app it is drawn as vectors ([src/ui/widgets.rs](src/ui/widgets.rs) `paint_logo`); its streaks stream downward while downloads are running.
- The wordmark is "Byte" in the text colour and "Rush" in the brand gradient.
- The default accent colour is "ByteRush" indigo (`#6270FF`).

To regenerate every icon (window, `.exe`, extension) after editing the SVG:

```sh
cargo run --example gen_icons --features icons
```

## Features

| Area | What it does |
|---|---|
| Multi-connection downloads | Splits a file into up to 32 parts downloaded in parallel, written straight to their offsets in a preallocated file |
| Dynamic segment splitting | When a connection finishes, it takes over half of the largest remaining part, so no connection sits idle |
| Rate-limit aware | On `429`/`503` the app reduces its connection count instead of failing; the refused part is picked up by a free connection |
| Pause / resume | Progress is saved per part; resuming continues where each part stopped, even after restarting the app |
| Retries | Exponential backoff per connection; a connection that keeps making progress resets its retry count |
| Servers without range support | Detected automatically; falls back to a single stream |
| Browser sessions | Downloads sent from the extension use the page's cookies, referrer and user agent; if a server rejects the browser headers, the app retries with only the cookie |
| Speed limiter | Global limit (Settings → Network) |
| Queues and scheduler | Any number of queues, each with a "downloads at once" limit, start/stop times and weekdays |
| Categories | Compressed, Documents, Music, Programs, Video, Images, Other; optionally saves each type into its own subfolder of the download folder (Settings → General) |
| File info probing | The New download dialog fetches name, size and resume support before you start |
| Batch add | Paste many links at once |
| Themes | 8 themes (Graphite, Midnight, Abyss, Ember, Daylight, Paper, Frost, High contrast) plus *Follow system*, and six accent colours; switching cross-fades the whole UI |
| Languages | English, Bahasa Indonesia, Español, Deutsch, Français, 简体中文, 日本語; follows the system language by default |
| System tray | Closing the window asks once whether to minimize to the tray (downloads keep running, browser links still arrive) or quit; the choice is remembered and can be changed in Settings → General. The tray icon’s menu has Open and Quit. |
| Start with Windows | Optional (Settings → General): ByteRush opens when you sign in, by default straight into the tray (*Start minimized*). Uses the per-user Run entry, so it also appears in Task Manager's Startup apps, and switching it off there is respected. |
| Update check | Settings → About: tells you when a newer release is on GitHub (at start and once a day, switchable). It sends one request to GitHub's public releases API and nothing about you |
| Compact title bar | Optional: the OS title bar is replaced by the app’s own bar with minimize/maximize/close, drag to move, double-click to maximize and resize edges |

Every animation goes through [src/ui/anim.rs](src/ui/anim.rs), so **Settings → Appearance → Animation speed / Reduce motion** controls all of them.

## Browser extension

The [extension/](extension) folder holds a Manifest V3 extension for Chrome, Edge, Brave, Opera and other Chromium browsers. Firefox (128 or newer) uses a packaged build with background scripts instead of a service worker (see below).

What it does:

- **Captures downloads.** When you click a download link whose type is in the list (zip, exe, mp4, pdf…) or that is larger than 25 MB, the browser download is cancelled and the link opens in ByteRush's *New download* dialog, together with the page's cookies. If the app isn't running, the browser keeps the download.
- **Context menu.** *Download link with ByteRush*, *Download media with ByteRush* (images, video, audio) and *Download all links on this page…*
- **Popup.** Shows the connection status, a capture on/off switch, a box to send a link, and a button to send every downloadable link on the current page.
- **Options page.** App port, file types, size threshold, excluded sites and cookie sharing.

### Install (unpacked)

**Chrome / Edge / Brave**
1. Open `chrome://extensions` (or `edge://extensions`).
2. Turn on **Developer mode**.
3. Click **Load unpacked** and choose the `extension` folder.
4. Pin the ByteRush icon to the toolbar.

**Firefox**
1. Open `about:debugging#/runtime/this-firefox`.
2. Run `scripts\package-extension.ps1` (see [Packaging](#packaging-for-the-stores)), then click **Load Temporary Add-on…** and choose `dist\byterush-extension-firefox-<version>.zip`.
3. Firefox asks before granting site access; allow it so the extension can reach the app and read cookies.

The extension talks to the app on `http://127.0.0.1:15160`. If you change the port in the app (Settings → Integration), change it in the extension's options too.

### Packaging for the stores

```powershell
powershell -ExecutionPolicy Bypass -File scripts\package-extension.ps1
```

This writes two zips to `dist\`, each with the manifest its store expects:

| File | Upload to | Manifest differences |
|---|---|---|
| `byterush-extension-chrome-<version>.zip` | Chrome Web Store, Microsoft Edge Add-ons | `background.service_worker` only; Firefox keys removed |
| `byterush-extension-firefox-<version>.zip` | addons.mozilla.org | `background.scripts`, add-on id, `data_collection_permissions: none` |

Bump `version` in `extension/manifest.json` before each upload; the stores reject a version they have already seen.

### Store listing

[store/](store) holds everything for submission: [listing text, permission justifications and data-use answers](store/listing.md), the [privacy policy](store/privacy-policy.md) (plus a hostable [HTML version](store/privacy-policy.html)), and the images in `store/assets` (five 1280×800 screenshots, 440×280 and 1400×560 promo tiles, and store icons). The images are built from `store/src/*.html` with `scripts
ender-store-assets.ps1`.

### Privacy

- Links and cookies are sent only to the app on your own computer (`127.0.0.1`).
- Cookies are sent only for single-link sends, only to that link's site, and can be turned off in the options.
- The app removes a download's cookie from its saved state once the download finishes.
- Nothing downloads without your confirmation in the app.

## Performance

ByteRush is built to stay fast with a long history. Measured with a simulated 6–12 months of heavy use (10,000 and 30,000 downloads) on Windows 11:

| | 10,000 downloads | 30,000 downloads |
|---|---|---|
| App work per frame | 0.5–0.8 ms | 0.6–1.0 ms |
| CPU while idle | ~0% | ~0–2% |
| CPU with 3 active downloads (focused / background) | ~20% / ~17% of one core | ~20–25% / ~11% |
| State file / save time | 3.0 MB / 14 ms | 9.1 MB / 45 ms |

How:
- **Incremental rows:** the list keeps a cache of display rows and only re-reads downloads that are running or changed ([src/ui/rows.rs](src/ui/rows.rs)). Filtering, sorting and sidebar counts are recomputed only when something they depend on changes, and only on-screen rows are animated.
- **Frame pacing:** redraws are continuous only while something moves, capped at 60 fps when focused and 20 fps in the background. A minimized window, or one in the tray, renders nothing at all; downloads continue and the window catches up when restored (measured 0.3% CPU in the tray with a download running).
- **Tray without busy-waiting:** “minimize to tray” minimizes the window and removes its taskbar button, rather than hiding it. eframe busy-waits at 100% CPU for redraws Windows never sends to hidden windows.
- **Renderer:** wgpu (Vulkan or Direct3D 12) is used when a GPU adapter is available, because Windows OpenGL drivers busy-wait for the display. Measured: about 100% vs 22% of a core at 120 fps. OpenGL is the fallback.
- **Saving:** finished downloads drop their per-connection part map, the state file is compact JSON, and saves run off the async threads. Progress of running downloads is saved every 15 s so a crash loses little.

Diagnostics (environment variables):
- `BYTERUSH_PERF=<file>` appends per-section timings (avg, p95, max) and repaint causes to `<file>` every 5 s.
- `BYTERUSH_RENDERER=glow|vulkan|dx12` forces a renderer; `BYTERUSH_SOFTWARE=1` uses Windows' software renderer.
- `BYTERUSH_DATA_DIR=<folder>` runs an isolated copy with its data in that folder, next to an installed ByteRush without touching it (no single-instance hand-over, no Start with Windows changes). Handy for testing and measuring.
- With `BYTERUSH_PERF` set, the log also records start-up steps, the time between frames (`ui.frame_gap`) and late frames ("hitch").
- `BYTERUSH_BENCH_STATE=<state.json> cargo test --release bench_history -- --ignored --nocapture` measures load and save time for a given history.

## Languages

UI text lives in [locales/](locales), one JSON file per language, embedded at build time. To add a language:

1. Copy `locales/en.json` to `locales/<code>.json` and translate the values. Keep every `{placeholder}`.
2. Add a variant to `Language` in [src/i18n.rs](src/i18n.rs) (`ALL`, `native_name`, `source` and `detect`).
3. Run `cargo test`. A test fails if any key is missing, extra, empty, or has different placeholders than English.

Chinese and Japanese use Windows’ own fonts (Microsoft YaHei, Yu Gothic) as fallbacks, so file names in those scripts render in every language.

## Using the app

- **Add**: `Ctrl+N`, the **Add** button, or paste a link anywhere in the window (`Ctrl+V`)
- **Start from the dialog**: `Ctrl+Enter`
- **Selection**: click, `Ctrl`+click, `Shift`+click, `Ctrl+A`
- **Space** pauses or resumes the selection, **Delete** removes it, **double-click** opens a finished file
- **Right-click** a row for open, show in folder, resume, pause, download again, move to queue, copy link and delete

From the command line, or from scripts:

```sh
ByteRush.exe --add https://example.com/file.zip      # a link (repeat --add for more)
ByteRush.exe links.txt                               # every link in a text file or .url shortcut
curl -X POST http://127.0.0.1:15160/add -d '{"url":"https://example.com/file.zip"}'
```

If ByteRush is already running, the links go to it; otherwise it starts with them in the New download dialog. The installer also adds ByteRush to Explorer's **Send to** menu (select `.url` shortcuts or link lists → Send to → ByteRush).

## Building

```sh
cargo run --release
cargo test
```

With the default MSVC toolchain (Visual Studio Build Tools installed), no extra setup is needed. With the `x86_64-pc-windows-gnu` toolchain, install MinGW-w64 (for example `winget install BrechtSanders.WinLibs.POSIX.MSVCRT`), copy [.cargo/config.example.toml](.cargo/config.example.toml) to `.cargo/config.toml` and fill in its paths.

App data (download list, queues, settings) is saved in `%APPDATA%\ByteRush\ByteRush\data\state.json`.

### Installer

```powershell
winget install JRSoftware.InnoSetup   # once; needs Inno Setup 6.7 or later
scripts\build-installer.ps1           # builds the release exe, then dist\ByteRush-<version>-setup-x64.exe
```

The installer ([installer/byterush.iss](installer/byterush.iss)):

- installs for the current user without an admin prompt (`%LOCALAPPDATA%\Programs\ByteRush`), or for all users in Program Files if you choose that;
- adds a Start menu shortcut (and optionally a desktop one) carrying the app's notification ID, so Windows notifications and taskbar grouping work;
- has 7 languages and follows Windows' light or dark mode;
- asks a running ByteRush to save and quit before an upgrade or uninstall;
- on uninstall, asks whether to also delete the download list and settings (downloaded files are never touched).

Silent install: `ByteRush-<version>-setup-x64.exe /VERYSILENT /CURRENTUSER`. The installer and the portable zip ship [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt) (opened from Settings → About); regenerate it with `python scripts/gen-third-party-licenses.py` when dependencies change. The wizard artwork is rendered from the logo by `scripts\render-installer-art.ps1`.

## Code layout

```
assets/            logo (SVG source, window PNG, .exe ICO)
build.rs           embeds the icon and version info into the .exe
examples/
  gen_icons.rs     renders the SVG into every icon size
extension/         browser extension (manifest, background, popup, options, icons)
installer/         Inno Setup script, wizard artwork, Indonesian and Chinese installer translations
src/
  engine.rs        download engine: segments, splitting, scheduling, retries, limiter, queues, persistence
  engine_tests.rs  end-to-end tests against a local HTTP server
  integration.rs   localhost endpoint used by the extension
  model.rs         records, segments, queues, settings, categories
  util.rs          formatting, file names, positional writes
  ui/              animation system, theme, widgets, list, sidebar, details panel, dialogs, toasts
```

## License

[MIT](LICENSE)
