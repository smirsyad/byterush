# Changelog

## 0.1.3 (2026-11-29)

- **About** page in Settings: version, links (website, problem reports, privacy policy), the MIT license, credits and the third-party licenses (`THIRD-PARTY-LICENSES.txt`, now shipped with the app).
- Compact title bar: the window has rounded corners on Windows 11, with a border in the theme's colour, matching the app's panels and controls.
- The minimize, maximize and close buttons now use Windows 11's glyph size (10 px); they were half that.

## 0.1.2 (2026-11-29)

- **Start with Windows** (Settings → General): opens ByteRush when you sign in, so scheduled queues run and browser links are caught from the start. With **Start minimized** (on by default) it starts quietly in the tray, without showing its window or a taskbar button. It also appears in Task Manager's Startup apps, and switching it off there is respected. The uninstaller removes it.
- Fixed: choosing **Quit** from the tray icon's menu made ByteRush crash while exiting (Windows logged an application error). Your download list was saved first, so nothing was lost.

## 0.1.1 (2026-11-29)

- Windows installer (`ByteRush-<version>-setup-x64.exe`): per-user install without admin rights, Start menu and optional desktop shortcut, 7 languages, light and dark mode, clean upgrade and uninstall.
- Only one copy of ByteRush runs at a time. Starting it again brings the open window to the front, even from the tray, instead of starting a second copy that would overwrite the first one's download list.
- ByteRush now saves its state when Windows shuts down or signs out, and when an installer closes it. Before, up to 15 seconds of download progress could be lost.

## 0.1.0 (2026-11-29)

First release.

### App (Windows)
- Multi-connection downloads (up to 32 parts) with dynamic segment splitting, pause/resume that survives restarts, per-connection retries, and automatic fallback for servers without range support.
- Rate-limit aware: on `429`/`503` the app uses fewer connections instead of failing.
- Browser sessions: links sent from the extension download with the page's cookies, referrer and user agent; if a server rejects the browser headers, the app retries with only the cookie. Cookies are removed from saved state when a download finishes.
- Queues with a per-queue concurrency limit and a scheduler (start/stop time, weekdays); global speed limit.
- Categories, search, sortable columns, a details panel with a live speed graph and connection map.
- Animated interface: 8 themes plus *Follow system*, 6 accent colours, optional compact title bar with built-in window controls, reduce-motion and animation-speed settings.
- English, Bahasa Indonesia, Español, Deutsch, Français, 简体中文 and 日本語.
- System tray: the first close asks whether to minimize to the tray or quit (remembered, changeable in Settings). Windows desktop notifications when downloads finish or fail while ByteRush isn't in front.
- Stays fast with long histories (tested with 30,000 downloads); near-zero CPU when idle, minimized or in the tray.

### Browser extension (Chrome, Edge, Firefox)
- Captures matching downloads and hands them to the app; the browser keeps the download if the app isn't running.
- Right-click actions for links, media and "all links on this page"; toolbar popup with status, capture switch and link sending.
