<p align="center"><img src="assets/icon-256.png" width="112" alt="ByteRush logo"></p>

<h1 align="center">ByteRush</h1>
<p align="center">A fast multi-connection download manager for the desktop, with an animated interface and a companion browser extension.</p>

ByteRush is written in Rust. Its feature set follows [AB Download Manager](https://github.com/amir1376/ab-download-manager), with its own design. Built with **egui/eframe** (GUI) and **tokio** + **reqwest** (networking, rustls TLS).

**[Download for Windows](https://github.com/smirsyad/byterush/releases/latest)** (installer or portable zip, Windows 10 and 11, x64). Already installed? Settings → About → **Update now** installs the latest version in place.

The companion browser extension (Chrome, Edge and other Chromium browsers, and Firefox) is attached to each release; see [Browser extension](#browser-extension).

## Screenshots

<p align="center"><img src="docs/screenshots/main-dark.png" alt="ByteRush main window in the dark Graphite theme: three downloads running at about 7.7 MB/s each under a 23.4 MB/s limit, plus failed, paused, queued and finished downloads grouped under Today. The sidebar shows the library, categories and queues (Night downloads starts at 02:00) and a usage card; the speed graph runs behind the logo. The details panel shows the selected video's size and progress, its live speed graph with the peak, and its 8 connections on the connection map." width="100%"></p>

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/new-download.png" alt="New download dialog: ByteRush checked the link (3.19 GB, resumable, multi-connection) and offers the file name, an optional checksum, the folder, the number of connections and a queue for Add to queue."></td>
    <td width="50%"><img src="docs/screenshots/context-menu.png" alt="Right-click menu on a finished download, each item with a drawn icon: open file, show in folder, show log, download again, move to queue, speed limit, copy link, check file again, copy checksum, remove or delete with the file in red, and keyboard shortcuts, with their keys."></td>
  </tr>
  <tr>
    <td align="center">Links are checked before you start: size, resume support, an optional checksum and the queue</td>
    <td align="center">Right-click for every action, including a speed limit per download and checking a file again</td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/screenshots/usage.png" alt="Download usage page, last 12 months: today, this month, the monthly average and the 12-month total (180 GB), with a bar per month; hovering a bar shows September 2026, 17.3 GB."></td>
    <td width="50%"><img src="docs/screenshots/settings.png" alt="Settings, General tab: notifications, desktop notifications, offering to download copied links, resuming when the connection is back, retrying failed downloads and unpacking archives, each a switch with a one-line explanation; a round arrow at the bottom shows there is more below."></td>
  </tr>
  <tr>
    <td align="center">How much you downloaded, by day or by month</td>
    <td align="center">Resumes after the network drops and retries failed downloads; everything applies instantly</td>
  </tr>
  <tr>
    <td colspan="2"><img src="docs/screenshots/main-light.png" alt="Main window in the light Daylight theme: two downloads running at about 11 MB/s each, one finished; the details panel shows the selected ISO at 46% with its speed graph and connection map."></td>
  </tr>
  <tr>
    <td colspan="2" align="center">8 themes, light and dark; here Daylight</td>
  </tr>
</table>

## Brand

The logo is a download arrow falling fast, with speed streaks, landing on a tray, on a violet → blue → cyan gradient (`#8B5CFF → #5B7CFF → #17C3F2`).

- Source: [assets/icon.svg](assets/icon.svg)
- Inside the app it shows the icon artwork at rest, and while downloads run it crossfades to a vector drawing ([src/ui/widgets.rs](src/ui/widgets.rs) `paint_logo`) whose streaks stream downward. A speed graph of the last 30 seconds runs behind the logo and wordmark.
- The wordmark is "Byte" in the text colour and "Rush" in the brand gradient.
- The default accent colour is "ByteRush" indigo (`#6270FF`).

To regenerate every icon (window, `.exe`, extension) after editing the SVG:

```sh
cargo run --example gen_icons --features icons
```

## Features

| Area | What it does |
|---|---|
| **Downloading** | |
| Multi-connection downloads | Splits a file into up to 32 parts downloaded in parallel over separate HTTP/1.1 connections (HTTP/2 would squeeze them into one), written straight to their offsets in a pre-sized sparse file, so starting a large download doesn't wait for the disk |
| Dynamic segment splitting | When a connection finishes, it takes over half of the largest remaining part, so no connection sits idle near the end |
| Rate-limit aware | On `429`/`503` the app reduces its connection count instead of failing; the refused part is picked up by a free connection |
| Pause / resume | Progress is saved per part; resuming continues where each part stopped, even after restarting the app |
| Retries | Exponential backoff per connection; a connection that keeps making progress resets its retry count |
| Resume when the connection is back | Downloads that stopped because the network went away continue on their own once it returns (on by default) |
| Retry failed downloads | A download stopped by a server error (5xx, rate limited) tries again after 2, 5 and 10 minutes, up to 3 times, even across a restart (on by default). The list says when, and the status bar counts them |
| Disk-full guard | When a drive gets down to its last 300 MB, downloads pause with a notification instead of failing halfway |
| Metered connections and battery | Settings → General: keep going, slow down to 1 MB/s, or pause; paused downloads continue once you're back on unmetered Wi-Fi or plugged in. The status bar shows when this is in effect |
| Servers without range support | Detected automatically; falls back to a single stream |
| FTP | `ftp://` links (anonymous, or with a login in the link): size and resume are checked first, and the file comes over several connections when the server allows it |
| Browser sessions | Downloads sent from the extension use the page's cookies, referrer and user agent; if a server rejects the browser headers, the app retries with only the cookie |
| **Control** | |
| Speed limits | A global limit (click the speed in the status bar, or Settings → Network), a limit for set hours and days (for example while you work; Settings → Network), a limit per queue, shared by its running downloads (Queues; the status bar shows when it applies), and a limit per download (right-click → Speed limit) |
| Queues and scheduler | Any number of queues, each with a "downloads at once" limit, start/stop times and weekdays |
| When downloads finish | Tray menu: do nothing, sleep or shut down once everything is done |
| Existing files | Keep both (the new one is renamed) or replace; set per download in the New download dialog, with a default in Settings → General |
| Checksums | ByteRush finds the checksum a download's site publishes (server headers, `SHA256SUMS`-style files next to the download, GitHub's per-asset SHA-256, or the hash the download page shows next to the link, read by the browser extension) or takes one you paste, and checks the finished file against it. The list, the details panel and a notification show the result and where the checksum came from; a mismatch offers to download again or delete the file; right-click to check a file again or copy its checksum. Switchable in Settings → General |
| Virus scan | Optional: Microsoft Defender scans each finished file and ByteRush warns you if it finds a threat. The scan runs on your PC |
| Unpack archives | Optional (Settings → General): a finished `.zip`, `.7z`, `.tar` or `.tar.gz` is unpacked into a folder named after it, and optionally deleted afterwards; an archive whose checksum doesn't match isn't unpacked, and nothing is written outside the new folder |
| **Adding downloads** | |
| File info probing | The New download dialog fetches name, size and resume support before you start, and warns about duplicates |
| Batch add | Paste many links at once, drop links or link files on the window, or let ByteRush offer links you copy in other apps |
| Command line and Send to | `ByteRush.exe --add <link>`, link lists and `.url` shortcuts, and Explorer's **Send to → ByteRush** (see [Using the app](#using-the-app)) |
| Categories | Compressed, Documents, Music, Programs, Video, Images, Other; optionally saves each type into its own subfolder of the download folder, with folder names you can change (Settings → General) |
| **Living with it** | |
| The list | Sorted by date added, downloads are grouped under Today, Yesterday, Earlier this week and Older (click a heading to fold it). Finished files show Windows' own icon for them, search highlights the match, and selecting several rows brings up a bar with their total size and actions for all of them |
| Usage page | Click the line under the logo or the usage card at the bottom of the sidebar: how much you downloaded over the last 7 days, 30 days or 12 months. Counted on your PC only |
| Details panel | Opens under the list for the selected download (`Ctrl+D` shows or hides it; drag its edge to resize), with its size and progress or finish time beside the status. **Info** (speed graph with its peak, sizes, time left or when it finished, connection map), **Connections** (each part's range, progress and state) and **Log** (what happened to the download: retries, throttling, checksum and scan results; unfinished downloads keep their last 50 lines across restarts). Long links and paths are shortened in the middle so the file name stays visible. Failure notifications and the right-click menu have **Show log** |
| Sidebar | Library, categories and queues, each with its count (zero counts fade). Queues say what they're doing ("Running · 2 of 3", "Starts 02:00", a limit); drag downloads onto one to move them there; **+** makes a new queue. A ring around *Downloading* fills with the overall progress. Arrow keys move between items, `Enter` opens one |
| Top bar | Add, resume / pause / remove (with nothing selected: **Resume all** and **Pause all**), the current queue by name, search with a match count ("3 of 120"), the details panel toggle, Queues (`Ctrl+Q`) and Settings |
| Status bar | Total speed and limit (click to change; a timed limit says until when), active, queued and finished counts (click to filter the list), time left, the next scheduled queue, free disk space (click to open the folder) and the browser integration state |
| Export and import | Settings → General: your download list, queues and settings in one file, as a backup or to move to another PC |
| Themes | 8 themes (Graphite, Midnight, Abyss, Ember, Daylight, Paper, Frost, High contrast) plus *Follow system*, and six accent colours; switching cross-fades the whole UI. `Ctrl +` / `Ctrl −` change the interface size |
| Languages | English, Bahasa Indonesia, Español, Deutsch, Français, 简体中文, 日本語; follows the system language by default |
| System tray | Closing the window asks once whether to minimize to the tray (downloads keep running, browser links still arrive) or quit; the choice is remembered and can be changed in Settings → General. The tray menu has pause/resume all, recent downloads and *When downloads finish*, and the taskbar button shows overall progress and how many downloads are running. Its preview has **Pause all** / **Resume all** buttons, and right-clicking it offers New download, Download the copied link and Open downloads folder |
| Start with Windows | Optional (Settings → General): ByteRush opens when you sign in, by default straight into the tray (*Start minimized*). Uses the per-user Run entry, so it also appears in Task Manager's Startup apps, and switching it off there is respected |
| Screen readers | The list, toolbar, sidebar, status bar, details panel, dialogs and settings have names and states for Narrator and NVDA, and notifications are read aloud when they appear |
| Portable mode | Put an empty file named `portable` next to `ByteRush.exe` and all data is kept in a `data` folder beside it (for USB sticks) |
| Updates | Settings → About tells you when a newer release is on GitHub (at start and once a day, switchable). **Update now** downloads the installer, checks it, installs it and restarts ByteRush; **Changelog** shows the release notes |
| Compact title bar | Optional: the OS title bar is replaced by the app’s own bar with minimize/maximize/close, drag to move, double-click to maximize and resize edges |

Motion is there to show cause and effect: dialogs grow from where you clicked, a card flies from **Download** into the new row, removed rows fly into the bin, play and pause morph into each other, a checksum result stamps in, a new top speed gets a "New best" glint, and icons react a little to hover and clicks. Every animation goes through [src/ui/anim.rs](src/ui/anim.rs), so **Settings → Appearance → Animation speed / Reduce motion** controls all of them.

## Browser extension

The [extension/](extension) folder holds a Manifest V3 extension for Chrome, Edge, Brave, Opera and other Chromium browsers. Firefox (128 or newer) uses a packaged build with background scripts instead of a service worker (see below).

What it does:

- **Captures downloads.** When you click a download link whose type is in the list (zip, exe, mp4, pdf…) or that is larger than 25 MB, the browser download is cancelled and the link opens in ByteRush's *New download* dialog, together with the page's cookies. If the app isn't running, the browser keeps the download.
- **Context menu.** *Download link with ByteRush*, *Download media with ByteRush* (images, video, audio) and *Download all links on this page…*
- **Popup.** Shows the connection status, a capture on/off switch, a box to send a link, and a button to send every downloadable link on the current page.
- **Videos on this page.** The popup lists the video files the page plays (also inside embedded players) with a Download button each. Video that's streamed in pieces (HLS/DASH) isn't supported yet; the popup says so.
- **Checksums from the page.** When it sends a link, or all links on a page, it looks on that page for the checksum shown next to each link or on a line naming its file, and passes just those hashes along, so ByteRush can check the finished files. If it can't tell which hash belongs to a file (several next to it, or one shared by two links), that file gets none.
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
- From the page itself, only the checksums for the links being sent are passed on, never the page's text.
- The app removes a download's cookie from its saved state once the download finishes.
- Nothing downloads without your confirmation in the app.

## Performance

ByteRush is built to stay fast with a long history. Measured with a simulated 6–12 months of heavy use (10,000 and 30,000 downloads, with event logs for the unfinished ones) on Windows 11, after 0.2.8:

| | 10,000 downloads | 30,000 downloads |
|---|---|---|
| Startup to window | ~0.3 s | ~0.3–1.0 s |
| App work per frame | 0.7–1.1 ms | 0.9–1.5 ms |
| CPU while idle (focused / minimized) | ~0–1% / 0% | ~0–1% / 0% |
| CPU with 3 active downloads (focused / background) | ~22–25% / ~7% of one core | ~25% / ~6% |
| State file / save time | 3.9 MB / 18 ms | 11.8 MB / 49 ms |

How:
- **Incremental rows:** the list keeps a cache of display rows and only re-reads downloads that are running or changed ([src/ui/rows.rs](src/ui/rows.rs)); one app-wide change counter tells it when nothing changed, so a long history costs nothing per frame. Filtering, sorting and sidebar counts are recomputed only when something they depend on changes, and only on-screen rows are animated.
- **Frame pacing:** redraws are continuous only while something moves, capped at 60 fps when focused and 30 fps in the background. A minimized window, or one in the tray, renders nothing at all; downloads continue and the window catches up when restored (measured 0.3% CPU in the tray with a download running).
- **Tray without busy-waiting:** “minimize to tray” minimizes the window and removes its taskbar button, rather than hiding it. eframe busy-waits at 100% CPU for redraws Windows never sends to hidden windows.
- **Renderer:** wgpu with Vulkan when a GPU supports it, otherwise Direct3D 12 (including WARP, Windows' software renderer, on PCs and VMs without a usable GPU), and OpenGL last. Windows OpenGL drivers busy-wait for the display (measured about 100% vs 22% of a core at 120 fps), so it is only the fallback. If a renderer fails to start, ByteRush relaunches itself with the next one. On laptops with two graphics chips it asks for the integrated one, so the dedicated GPU can stay asleep.
- **Memory:** about 200 MB with the window open (Task Manager; about 260 MB with 30,000 downloads) and 2–20 MB when minimized or in the tray, where its idle memory is handed back to Windows. Fonts are read from disk as needed instead of copied into memory.
- **Disk writes:** each connection buffers up to 256 KB and flushes at least every 150 ms, off the async threads, so many fast connections don't turn into thousands of tiny writes.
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

- **Add**: `Ctrl+N`, the **Add** button, paste a link anywhere in the window (`Ctrl+V`), or drop links or link files on it
- **Start from the dialog**: `Ctrl+Enter`
- **Search**: `Ctrl+F`
- **Selection**: click, `Ctrl`+click, `Shift`+click, `Ctrl+A`; arrow keys, `Home`, `End`, `PgUp`, `PgDn` move, `Shift` + arrows extend
- **Enter** or **double-click** opens a finished file (or pauses and resumes one in progress), **Space** pauses or resumes the selection, **Ctrl+C** copies its links
- **Delete** removes the selection from the list (files stay), **Shift+Delete** deletes the files too
- **Ctrl+D** shows or hides the details panel, **Ctrl+Q** opens Queues, **Ctrl+,** opens Settings; **Ctrl +**, **Ctrl −**, **Ctrl 0** change the interface size
- **Drag** rows onto a queue in the sidebar to move them there; a finished file dragged out of the window goes to Explorer or another app
- **Right-click** a row for open, show in folder, show log, resume, pause, refresh link, download again, move to queue, speed limit, copy link, check file again, copy checksum and delete
- **F1** (or `?`) lists every shortcut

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

App data (download list, queues, settings) is saved in `%APPDATA%\ByteRush\ByteRush\data\state.json` (or `data\` beside the exe in portable mode). While downloads run, their progress goes to a small `progress.json` next to it every 15 s, so the whole history isn't rewritten each time.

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
docs/              GitHub Pages site (privacy policy) and README screenshots
locales/           UI text, one JSON file per language
scripts/           installer, extension packaging, store art and third-party license scripts
store/             browser store listing, privacy policy, store images
winget/            winget package manifests
src/
  main.rs          start-up: renderer choice and fallback, single instance, command-line links
  engine.rs        download engine: segments, splitting, scheduling, retries, limiters, queues,
                   network/disk/power guards, updates, persistence, export/import, per-download log
  engine_tests.rs  end-to-end tests against a local HTTP server
  integration.rs   localhost endpoint used by the extension and the command line
  checksum.rs      finding a download's published checksum (headers, checksum files, GitHub)
  ftp.rs           minimal FTP client for downloads (login, size, resume, passive data)
  model.rs         records, segments, queues, settings, categories
  dropzone.rs      links from dropped files, .url shortcuts and text
  notify.rs        Windows notifications
  autostart.rs     Start with Windows (per-user Run entry)
  win32.rs         Windows calls: tray window, taskbar progress and buttons, jump list, file icons,
                   disk space, metered/battery state
  i18n.rs          languages and translation lookup
  perf.rs          BYTERUSH_PERF timing log
  util.rs          formatting, file names, positional writes
  ui/              animation system, theme, widgets, list, sidebar, details panel, dialogs, toasts, tray
```

## License

[MIT](LICENSE)
