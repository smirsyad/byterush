# Changelog

## 0.2.9 (2026-12-04)

- Opening the details panel no longer hides the selected download: the list now scrolls with the panel as it slides up (or as you drag its edge higher), so the row stays in view.

- Details panel, tidied: Info, Connections and Log now head the area they switch; a line beside the status says the size and when it finished (or how far it has got); finished files show their own icon, the time they finished and were added, and a short summary where the empty speed graph was; the graph's number is labelled as the peak; long links and paths are shortened in the middle so the file name stays visible (hover for the full text); Copy link is a proper button; empty Connections and Log tabs say so in the middle, with an icon; and the Connections list shows when there are more parts below.

- Faster with a long history: the download list no longer checks every download on every frame to find what changed. With 30,000 downloads, the app's work per frame drops from 1.5–2.7 ms to 0.9–1.5 ms, and CPU in the background while downloading from about 10% to 6% of a core.

- A download you add scrolls into view: if the list was scrolled away from where it lands, it now comes to the new row (unless the current filter or search hides it).
- Errors in plain words: "The file isn't on the server any more (404)", "The server refused it; the link may have expired (403)", "Couldn't reach the server" and so on, in the list, the details panel and notifications. The server's own message is still in the Log tab and on hover, and a refused or missing file offers **Refresh link…** in the details panel.
- A download waiting in a scheduled queue says when it starts ("Starts 02:00") instead of "Ready".
- The right-click menu leaves out what can never apply: no Resume or Refresh link on a finished file, no checksum items when there's no checksum. Items that will apply later (Open file while downloading) still show greyed out.
- Settings tabs have icons, drawn like the sidebar's.
- Details panel: the "more below" arrow sits at the right edge of the Connections list instead of over the Progress column, the Log tab gets the same arrow when you've scrolled up, and a finished download shows how many connections it used ("8") rather than "8 max".

## 0.2.8 (2026-12-04)

- The logo is smooth at every size: at rest it's the app icon's artwork scaled down with a proper filter (the drawn version had stepped edges, most visibly on the arrow), and it hands over to the animated drawing while downloading.
- **From the dialog to the list in one motion**: clicking Download or Add to queue sends a small card with the file's icon and name from the button to the new download's place in the list, and the row slides in as it lands (up to six, one after another, for several links). Reduce motion turns it off.
- New download: a long link no longer makes the dialog taller until its buttons drop off the bottom of the window. Each link stays on one line (scroll sideways to see the rest), the field shows up to four links, and in a short window the fields scroll while Cancel, Add to queue and Download stay in view.

- Icons and text line up across the app: labels are centred on their letters' visible height rather than the font's box, which sat them a pixel or two low beside icons in the sidebar, buttons, menus and the status bar.
- The right-click menu and the details panel's buttons use drawn icons in place of emoji, which sat high and didn't all fit their actions ("Show log" had a tag, "Copy link" a pencil). Delete with file has a bin in red.
- Icons react to the pointer: a small gesture on hover (the chain links part, the pencil tilts, the keyboard's keys press in turn), and a slight press and spring-back when clicked, on buttons, menu items and sidebar items. Reduce motion turns it off.
- The speed graph is back behind the logo and wordmark, across the whole brand area, and smoother: a curve rather than straight segments, in the brand's colours, fading in from the logo, kept low enough that the text stays clear, with a small dot at its live end.
- Lighter while downloading on high-refresh monitors: the window is meant to redraw at most 60 times a second for live progress, but the status bar's speed readout (whenever its width changed with the digits) and a toast's countdown bar kept it at the display's full rate, 90 to 120 frames a second on a 120 Hz screen. Both now follow the 60 fps pace; a toast still slides in and out at full smoothness.
- Browser extension: no more "Cannot create item with duplicate id" errors on the extensions page in some Chromium browsers (seen in Helium), where the right-click menu could be set up twice at once.
- Settings, tidied: every setting is headed in one style, toggles, buttons and fields share one right edge, the choice controls span the full width, and speed limits read "5 MB/s" rather than "5120 KB/s" (typing "5 MB" works too).
- Settings shows when a tab has more below: the edge fades out and a small round arrow appears at the bottom; click it to scroll down a page. The top edge fades once you've scrolled.

## 0.2.7 (2026-12-04)

**Top bar**
- The speed graph beside the logo now sits right of the wordmark, above the status line, so it never runs under the text.
- The toolbar's controls share one height, so the resume/pause/remove group lines up with Add and the other buttons.
- With nothing selected, ▶ and ❚❚ act on everything (**Resume all**, **Pause all**) instead of sitting greyed out.
- The queue button shows its queue's name ("Main queue"), folding to the icon when the window is narrow.
- The search box shows a faint **Ctrl+F** when empty, and how many downloads match ("3 of 120") while you type.
- New shortcuts: **Ctrl+D** shows or hides the details panel, **Ctrl+Q** opens Queues. Both are in their tooltips and the F1 list.
- The buttons on the right are in a clearer order: the details-panel toggle beside the search box, then Queues and Settings at the end.

**Sidebar**
- Library, category and queue icons are drawn to match the toolbar's: one size and line weight, each in its colour, with a small hover motion.
- A count of zero fades away (the selected item keeps its count).
- A **+** next to QUEUES makes a new queue and opens it in Queues.
- Queues say what they're doing under their name: "Running · 2 of 3", "Starts 02:00" or "Limit 512 KB/s".
- Drag downloads onto a queue in the sidebar to move them there; it lights up while you hover it. Finished downloads still drag out to Explorer, once the pointer leaves the window.
- Arrow keys move between sidebar items and Enter or Space opens one.
- When there's room, a small card at the bottom shows today's and this month's downloads over a week of bars, and opens the usage page.

## 0.2.6 (2026-12-02)

**Eye candy** (each plays once, or only while downloading; Reduce motion turns them off)
- **Play/pause morph**: a download's quick pause/resume button folds its ▶ into ❚❚ and back instead of swapping icons.
- **Dialogs grow from where you clicked**: New download grows out of the Add button, Settings out of the gear, and so on, and shrinks back into it. Opened from the keyboard, they still open from the centre.
- **Checksum stamp**: when a check finishes, the ✔ stamps onto the row with a small overshoot and a ring that spreads and fades; a mismatch line shakes once.
- **All done**: when the last running download finishes, the logo hops once and a green ring spreads from it.
- **New best**: when your total speed beats its best (held for 2 seconds, above 1 MB/s), "New best: 48 MB/s" glints next to the speed in the status bar. The best is remembered.
- **Progress ring**: while downloads run, a thin ring around the sidebar's Downloading icon fills with their overall progress.
- **Into the bin**: removed downloads fly in an arc into the toolbar's bin, whose lid bumps as they land.
- **Drag-out picture**: dragging a finished download out to Explorer or the desktop shows its Windows icon under the pointer (two stacked for several files).

- Removing a download no longer makes the rows below it jump for a moment as the "Removed" notification appears.

## 0.2.5 (2026-12-02)

- **FTP downloads**: `ftp://` links work like web links: size and resume are checked first, and the file comes over several connections when the server allows it (fewer if it limits connections). Logins in the link (`ftp://user:password@host/…`) are used; otherwise it logs in anonymously.
- **More archives unpacked**: Settings → Unpack archives now handles `.7z`, `.tar` and `.tar.gz` too, with the same rule that nothing is written outside the new folder. A new option deletes the archive once it was unpacked.
- **Retry countdown**: a failed download waiting to be tried again says "Retrying in 3 min" under its name, and the status bar counts them ("2 retrying soon"; click to see them).
- **Download the video a page plays** (browser extension 0.1.4): the popup lists the video files the page plays, also inside embedded players, each with a Download button. Video streamed in pieces (HLS/DASH) isn't supported yet, and the popup says so.
- **Queue limits show**: while a queue's speed limit is slowing its downloads, the status bar says so ("Night downloads: 512 KB/s"), and pointing at the queue in the sidebar shows its limit.
- **Screen readers, part 3**: text fields, sliders and number boxes (the New download dialog, Settings, Queues, the search box, times of day) now have names, tied to their visible labels. Found with a check of what Narrator and NVDA get from every screen.
- A retry planned before ByteRush closed is now kept across more than one restart.

## 0.2.4 (2026-12-01)

- **Retry failed downloads** (Settings → General, on by default): a download stopped by a server error (5xx, rate limited) tries again after 2, 5 and 10 minutes, up to 3 times. The notification says when, each attempt is in the download's Log, and a planned retry still happens after ByteRush is closed and opened again. Starting or pausing it yourself cancels the plan.
- **Speed limit per queue** (Queues): one limit shared by all of the queue's running downloads, so a big overnight queue can stay slow while other downloads run at full speed. It applies at once to downloads already running.
- **The Log is kept**: unfinished and failed downloads keep the last 50 lines of their Log when ByteRush closes, so you can still see why something failed yesterday. Finished downloads don't keep theirs.
- **Show log**: failure notifications and every download's right-click menu open the details panel on that download's Log.
- **Check file again** and **Copy checksum** (right-click a finished download that has a checksum): hash the file again, for example after copying it back from a backup, or copy the expected hash.
- The Log tab's times now sit on the same line as their messages.
- The details panel remembers its last tab (Info, Connections, Log), and the Log now also notes checksums found in the server's headers or handed over from the New download dialog.
- **Selection bar**: with several downloads selected, a bar rises from the bottom of the list with how many and their total size, and Resume, Pause, Move to queue and Remove for all of them.
- **Search highlights the match**: while you search, the matching part of each file name is highlighted.
- **Clear list moved to the toolbar**: in the Completed view a toolbar button clears the list (files stay on disk; Undo on the notification). The bar above the column headers is gone, so the list no longer jumps down when you open that view.
- **Date headings in the list**: sorted by date added, downloads are grouped under Today, Yesterday, Earlier this week and Older. Click a heading to fold that group away; it stays folded next time.
- **Real file icons**: finished downloads show the icon Windows uses for them (your PDF reader's for a .pdf, an installer's own icon), instead of only the category mark.
- **Unpack zip files** (Settings → General, off by default): a finished .zip is unpacked into a folder named after it, with a notification that opens it. The zip is kept; a zip whose checksum doesn't match isn't unpacked, and nothing is ever written outside the new folder.
- **Taskbar preview buttons**: point at ByteRush on the taskbar for **Pause all** and **Resume all** under its preview, without opening the window.
- **Taskbar right-click menu**: right-click ByteRush on the taskbar or in Start for **New download**, **Download the copied link** and **Open downloads folder**. They work whether ByteRush is open or not.
- **Checksums for "Download all links"** (browser extension 0.1.3): the extension now finds the checksum the page shows for each link, not only for single links, and the New download dialog's downloads are checked against them. A hash it can't tie to one file (several next to it, or one shared by two links) isn't used.
- **Screen readers, part 2**: the details panel (name and status, link, save location, size, speed, time left, connections, checksum result, each part on the Connections tab), the New download dialog's file card, theme choices, the queue list and the sidebar headings now have names. Notifications are read aloud when they appear (errors straight away), without moving the focus.

## 0.2.3 (2026-12-01)

- **Checksums found automatically** (Settings → General, on by default): when you add a download, ByteRush looks for the checksum its site publishes (in the server's headers, in checksum files such as `SHA256SUMS` or `file.iso.sha256` next to the download, or GitHub's SHA-256 for release assets) and checks the finished file against it. The New download dialog fills it in and says where it came from. A hash is only used when it clearly belongs to the file, and the lookups go only to the download's own server (and GitHub), without your cookies.
- **Checksums from the download page** (browser extension 0.1.2): when you send one link from a page that shows its hash next to the link or on a line naming the file, the New download dialog fills it in ("SHA-256 from the download page"). Only that hash is sent to ByteRush; if the page lists several and it can't tell which is this file's, nothing is used.
- **Speed limit at set times** (Settings → Network): a limit for certain hours and days, for example while you work. With the overall limit on too, the lower one applies; the status bar says "limit 2 MB/s until 18:00".
- **Folder names for sort by type** (Settings → General): name the Video, Music, Documents… folders yourself, for example "Videos".
- **Details panel tabs**: **Connections** lists each part (range, progress, state) and **Log** shows what happened to the download this session: when it started, how it was split, retries and their errors, throttling, checksum and virus-scan results.
- **Portable mode**: an empty file named `portable` next to `ByteRush.exe` keeps all data in a `data` folder beside it, for USB sticks. Settings → About says when it's on.
- **Screen readers**: the list rows ("file, status, 45%"), toolbar, sidebar, status bar, settings switches and choices, and notification buttons now have names and states for Narrator and NVDA.
- Saving is lighter with a long history: while downloads run, only their progress is written (to a small separate file) every 15 s instead of the whole list, and looking up a download no longer scans the list.
- **Checksum results stay visible**: finished downloads show "✔ SHA-256 verified" or "Checksum doesn't match" under their name, and the details panel shows what the file was checked against (hover for the expected hash). A mismatch notification explains where the expected checksum came from and offers **Download again** and **Delete with file**.

## 0.2.2 (2026-11-30)

- **Resume when the connection is back** (Settings → General, on by default): downloads that stopped because the network went away continue on their own once their server is reachable again.
- **Disk-full guard**: downloads pause, with a notification, when their drive gets down to its last 300 MB, instead of failing halfway through a write.
- **On a metered connection** and **On battery power** (Settings → General): keep going, slow down to 1 MB/s, or pause. Paused downloads continue when the connection or power changes back, and the status bar shows when this is in effect.
- **Speed limit per download**: right-click a download → Speed limit (256 KB/s to 10 MB/s, or none). It applies straight away and is remembered.
- **When a file already exists**: the New download dialog says so and lets you keep both (the new one is renamed) or replace it; Settings → General sets the default.
- **Command line and Send to**: `ByteRush.exe --add <link>`, plain links, or files holding links (`.url` shortcuts, `.txt` lists) open in the New download dialog, in the ByteRush that's already running if there is one. The installer adds ByteRush to Explorer's **Send to** menu.
- **Export and import** (Settings → General): one file with your download list, queues and settings, to keep as a backup or move to another PC. Importing skips downloads you already have.
- **Scan finished downloads** (Settings → General, off by default): Microsoft Defender checks each finished file and warns you if it finds a threat.

## 0.2.1 (2026-11-30)

- Narrowing the window no longer makes list columns vanish: they fold away smoothly (and come back when it widens).
- Status bar items (time left, free space, the next scheduled queue, "Then: shut down", the speed-limit badge) fade in and out instead of popping, and neighbours glide into place.
- Download progress stays more fluid when ByteRush isn't the active window (30 instead of 20 updates a second).
- **Much faster downloads from many sites**: on servers that use HTTP/2 (GitHub, most CDNs, Cloudflare-hosted sites), all of a download's connections used to share one connection, so it was no faster than a browser. Each connection is now really separate: a 57 MB file from GitHub took 12–16 s instead of 75 s in our test.
- No more stall at the start of big downloads: Windows used to fill the new file with zeros up to where each connection starts writing (about 1.7 s for a 4 GB file on a fast SSD, much longer on a hard drive, and twice the disk writes). Files are now created without that, and are ordinary files once complete.
- Received data is written in bigger pieces (every 256 KB or 150 ms) instead of one small write per network packet, without holding up other downloads while the disk is busy.
- When one connection lags at the end of a download, a free connection now takes over half of what it has left, so the last part no longer holds everything up.
- Fixed: ByteRush couldn't start on PCs without a usable graphics driver for Vulkan, such as virtual machines, some remote desktop sessions and older graphics cards. It now uses Direct3D 12 there, including Windows' built-in software renderer, and if a renderer still fails to start, ByteRush tries the next one by itself instead of closing. `BYTERUSH_SOFTWARE=1` forces the software renderer (for broken graphics drivers).

## 0.2.0 (2026-11-30)

**Status bar**
- Click the speed to set or remove a speed limit (No limit, 1/5/10/25 MB/s or your own); while one is on, a "limit 5 MB/s" badge shows next to the speed.
- Click "3 active", "1 queued" or "4 completed" to jump to that view. The numbers roll when they change.
- A thin progress line along the top of the bar shows all running downloads together, with "about 4 min left".
- Shows what's coming: "Then: shut down ✕" when an action is set for when downloads finish (click to cancel) and "“Main queue” starts 22:00" for the next scheduled queue.
- Free space on the download folder's drive, amber when the remaining downloads wouldn't fit (click to open the folder).
- The browser integration status explains itself on hover (port, whether the extension has connected), opens its settings on click, and retries after an error.
- In narrow windows the counts shrink to icons and the integration status to its dot.

**Eye candy** (all play once or only while downloading; Reduce motion turns them off)
- A finished download gets a soft green sweep across its row and a check that pops onto its icon; the sidebar count bumps.
- Running downloads' progress bars use ByteRush's violet-to-cyan gradient.
- New downloads slide into the list with a highlight that fades.
- A badge on the taskbar button shows how many downloads are running.
- Dragging links over the window: a marching border, a bouncing logo, and "Drop to download 5 links".
- Changing the theme or accent colour sends a ripple out from where you clicked.
- The logo drops in when ByteRush starts.
- Details panel: the speed graph's line takes the brand gradient with a soft glow at the live point; connection-map parts are coloured by position and flash as each one completes.
- Optional (Settings → Appearance): a little confetti when a download over 1 GB or a whole queue finishes.

## 0.1.9 (2026-11-30)

- Every view has its own empty state: Downloading, Completed, Unfinished, each category and queue, and searches with no results (with **Clear search**).
- The right-click menu keeps every item in place (greyed out when it doesn't apply), shows each item's shortcut, and groups related items.
- New shortcuts: **Ctrl+F** search, **Ctrl+C** copy link, **Ctrl+,** settings. **F1** (or **?**) shows all keyboard shortcuts.
- When several downloads finish close together, one notification says "3 downloads finished" with **Show**, instead of a stack.
- Text sizes follow Windows 11's type scale, and spacing is more even.
- Better contrast: secondary and faint text, and the green, amber and red status colours, are readable on every theme (WCAG AA), notably on Daylight, Paper and Frost.
- Narrow windows: below 900 px wide the sidebar folds to icons (names on hover), and the list drops the least important columns first.
- The details panel can be resized by dragging its top edge (double-click to reset); the speed graph grows with it.
- Thin scrollbars that appear when you point at a list, like Windows 11's.
- Download usage page: last 7 days, 30 days or 12 months, with daily or monthly averages, gridlines, an average line, and a card for the bar you point at.
- Icons respond when you point at them: the bin's lid lifts, the gear turns, the arrow leaves the box, the folder opens, play leans forward, the details-panel icon rises. One short motion each, nothing that keeps running, and none with Reduce motion on.
- Uses much less memory: about 190 MB instead of 340 MB with the window open (Task Manager), and almost none while minimized or in the tray. On laptops with two graphics chips, ByteRush now uses the integrated one, so the dedicated GPU can stay asleep (better battery life). Fonts are read from disk as needed instead of copied into memory.

## 0.1.8 (2026-11-30)

- Fixed: ByteRush could crash on start, before its window opened, with some AMD graphics drivers (seen with the November 2026 AMD driver). It no longer touches the OpenGL driver unless it has to.
- **Update now** (Settings → About, and on the "new version" notification): downloads the installer, checks it against the release's SHA-256 checksums, and installs it; ByteRush restarts on the new version. Portable copies still open the release page.
- **When downloads finish** (tray menu): do nothing, sleep, or shut down. A notification gives 30 seconds to cancel; it runs once, then goes back to doing nothing.
- **Checksum** field in the New download dialog (SHA-256, SHA-512, SHA-1 or MD5): the file is checked when it finishes, with a notification saying whether it matches.
- **Changelog** in Settings → About: the latest releases' notes, loaded from GitHub when you open it.

## 0.1.7 (2026-11-29)

- **Update check**: ByteRush tells you when a new version is out (a notification with a Download button, and Settings → About). It asks GitHub once at start and once a day; nothing about you is sent. Switch it off in Settings → About, or check by hand there.
- Adding a link that is already in your list says so ("Already in your list: …"), with **Show** to jump to it.
- The tray icon's menu has **Pause all**, **Resume all** and **Recent downloads** (the last three finished files; click one to open it).
- **Interface size** (Settings → Appearance, 70–160%), also with Ctrl + / Ctrl − / Ctrl 0. Remembered.
- **Download usage** page: click the line under the logo for today, this month, the last 30 days and a day-by-day chart.
- Browser extension 0.1.1: fixed "Unchecked runtime.lastError: Download must be in progress" on the extension's error page in Chromium browsers (seen in Helium), when a download was cancelled or stopped before the extension handled it. Downloads ByteRush takes over are now cancelled before the browser starts saving them, so with "Ask where to save each file" on, no Save As dialog flashes up for them.

## 0.1.6 (2026-11-29)

- Under the ByteRush logo: what's downloading and how fast, or, when idle, how much you downloaded today and this month (one at a time). The amounts are counted on this PC and kept for about a year.
- A faint graph of the total download speed over the last 30 seconds runs behind the logo while downloading, and fades away when it stops.
- **Sort into folders by type** (Settings → General): new downloads go into Video, Music, Documents, Programs, Compressed or Images subfolders of the download folder (other files stay in the folder itself). The New download dialog says which folder; choosing a different folder there still wins.

## 0.1.5 (2026-11-29)

- The window reopens where you left it: same size, position and maximized state (if that monitor is still connected).
- Accent colour **Windows accent** (Settings → Appearance) follows the colour set in Windows, including when you change it there, with readable dark text on light accents.
- **Clear list** above the Completed view removes finished downloads from the list (files stay; Undo on the notification), and Settings → General can remove them automatically after a day, a week or a month.
- First run: the empty list shows a short, optional setup: browser extension (shows when it's connected), download folder and Start with Windows.
- The status bar's text, speed arrow and separators sit on one line, and the text after the speed glides instead of jumping when the speed changes width.
- **Refresh link…** (right-click a stopped or failed download): give it a new link when the old one expired. If the new link is the same file, the download continues from where it stopped; if not, ByteRush says why and offers to start over.
- Drag finished downloads out of ByteRush into Explorer, chat apps or editors (files are copied, never moved).
- Optional (Settings → General): when you copy a link to a file in another app, a notification offers to download it.
- List columns: drag a header's edge to resize, drag a header to reorder, right-click the header to show or hide columns or reset them. Your layout is remembered.
- **Compact list** (Settings → Appearance): one-line rows, so more downloads fit on screen.
- Better contrast: text on light accent colours (emerald, sunset, cyan, light Windows accents) is now dark instead of white.

## 0.1.4 (2026-11-29)

- The tray icon's tooltip shows the download status, for example "2 downloading · 45% · 3.2 MB/s", and keeps updating while ByteRush is in the tray. Screen readers read it on the icon.
- Easter egg: click the ByteRush logo in the top-left corner.
- Fixed: if another program (Task Manager, a window tool) restored ByteRush's window while it was in the tray, the window came back without its taskbar button and the close button stopped working.
- Smoother on high-refresh screens: transitions (hover, dialogs, panels, notifications) now run at your display's refresh rate (120/144 Hz) instead of 60 fps. Download progress stays at 60 fps to keep CPU use low, and the empty-list animation uses half the frames it did.
- The interface uses Windows' own font (Segoe UI Variable on Windows 11, Segoe UI on Windows 10).
- Download progress on the taskbar button.
- Removing downloads is instant, with **Undo** on the notification, instead of a confirmation dialog. Files are kept; **Delete with file…** (or Shift+Delete) still asks first.
- Pause/resume (or open), show in folder and remove buttons appear when you hover a download.
- Drag links from your browser, selected text with links, internet shortcuts (.url) or text files of links onto the window to download them.
- "Download complete" notifications, in the app and in Windows, have **Open** and **Show in folder** buttons. Hovering an in-app notification pauses its countdown, and clicking one no longer clicks what is underneath.
- Progress percentages, speeds and downloaded sizes ease to their new values instead of jumping.
- Keyboard navigation: arrow keys, Home/End and Page Up/Down move through the list (Shift extends the selection), Enter opens or pauses/resumes, and controls reached with Tab show a focus outline.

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
