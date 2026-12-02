# ByteRush browser extension: store listing

Copy-ready text and answers for the Chrome Web Store, Microsoft Edge Add-ons and Firefox Add-ons (AMO).
All links are filled in; the text below is ready to paste.

## Packages and images

| Store | Package | Icon | Screenshots | Promo images |
|---|---|---|---|---|
| Chrome Web Store | `dist/byterush-extension-chrome-0.1.1.zip` | `assets/chrome-store-icon-128.png` | `assets/screenshot-1…5-*-1280x800.png` | Small `assets/promo-small-440x280.png` (required), marquee `assets/promo-marquee-1400x560.png` (optional) |
| Edge Add-ons | `dist/byterush-extension-chrome-0.1.1.zip` | `assets/edge-logo-300.png` | same 5 screenshots | Small `promo-small-440x280.png`, large `promo-marquee-1400x560.png` (both optional) |
| Firefox AMO | `dist/byterush-extension-firefox-0.1.1.zip` | taken from the package | same 5 screenshots | — |

Rebuild the images with `scripts\render-store-assets.ps1` and the packages with `scripts\package-extension.ps1`.

## Name and summary

- **Name:** ByteRush Download Manager
- **Summary** (Chrome and Edge, 132 characters max; also AMO's summary):
  > Send downloads, links and media to the ByteRush desktop app for fast multi-connection downloading.
- **Category:** Chrome: Productivity → Tools. Edge: Productivity. AMO: Download Management.
- **Language:** English

## Description

> **Requires the ByteRush desktop app (Windows), free from https://github.com/smirsyad/byterush/releases/latest.**
>
> ByteRush is a download manager that splits each file across up to 32 connections, so large downloads finish faster. They can also be paused, resumed after a restart, queued and scheduled. This extension connects your browser to the ByteRush app on your computer.
>
> **What it does**
> • Captures downloads: when you click a download link for a file type you choose (zip, exe, mp4, pdf and more), or for any file larger than a size you set, the link opens in ByteRush instead of the browser.
> • Keeps your session: files behind a login download with the same cookies and referrer the page used.
> • Right-click menu: “Download link with ByteRush” on links, “Download media with ByteRush” on images, video and audio, and “Download all links on this page…” on pages.
> • Toolbar popup: see whether ByteRush is running, turn capture on or off, send any link, or grab every file link on the current page.
> • If the app isn’t running, your browser handles the download as usual. Nothing is lost.
>
> **Private by design**
> The extension talks only to the ByteRush app on your own computer (127.0.0.1). It has no servers, no analytics and no tracking. Cookies are shared only for the single link you download, and the app deletes them when that download finishes. Every link opens in ByteRush’s “New download” window for you to confirm. Nothing downloads without your approval.
>
> Privacy policy: https://smirsyad.github.io/byterush/privacy-policy.html

## Single purpose (Chrome Web Store)

> Hand downloads and links from the browser to the ByteRush download manager app running on the same computer.

## Permission justifications

| Permission | Justification |
|---|---|
| `downloads` | Detects downloads the user starts so matching ones can be handed to the ByteRush app, cancels the browser copy, and gives the download back to the browser if the app is unavailable. |
| `contextMenus` | Adds “Download link with ByteRush”, “Download media with ByteRush” and “Download all links on this page…” to the right-click menu. |
| `storage` | Saves the extension’s settings (app port, capture on/off, file types, size threshold, excluded sites, cookie sharing) on the user’s device. |
| `cookies` | Reads the cookies of the site a download comes from, only for that single link, so downloads that require the user’s login work in the app. Sent only to the local app; can be turned off in the options. |
| `scripting` | When the user chooses “Download all links on this page…”, reads the link addresses on that page so they can be sent to the app. When links are sent, looks on their page for the checksum shown for each file, so the app can check the downloads; only those checksums are sent, to the local app. When the popup is opened, lists the video files the page plays so the user can send one to the app. Runs only on those user actions. |
| `notifications` | Tells the user when the ByteRush app isn’t running or a link couldn’t be sent. |
| Host permission `<all_urls>` | Needed to read cookies for, and collect links from, whatever site the user downloads from (unknown in advance), and to reach the local app at `http://127.0.0.1`. |
| Remote code | No. All code ships in the package; nothing is downloaded or evaluated at runtime. |

## Data usage answers

The extension sends download links, file names, the referrer, the browser user agent and (optionally) the site’s cookies **only to the ByteRush app on the same computer** over `127.0.0.1`. Nothing is sent to the developer or anyone else.

**Decision for you before submitting:**

- **Chrome Web Store, Privacy practices tab.** The recommended, conservative choice is to declare **Authentication information** (cookies) and **Web history** (download links). Then tick all three certifications: you don’t sell or transfer the data, don’t use it for unrelated purposes, and don’t use it for creditworthiness. Reviewers expect a declaration for an extension with the `cookies` permission, and declaring it avoids a rejection over undeclared data.
- **Firefox AMO.** The package declares `data_collection_permissions: { required: ["none"] }`, because Mozilla’s definition covers data leaving the device, and this data doesn’t. If a reviewer disagrees, change it to `["authenticationInfo", "browsingActivity"]` in `extension/manifest.json`. Firefox will then show those categories at install time.
- **Edge.** Edge has no data form; link the privacy policy.

## Notes for reviewers

> This extension needs the ByteRush desktop app, which listens on `http://127.0.0.1:15160`. To test without it, open the popup: it shows “Not running”, and browser downloads continue normally. With the app running, click any link to a .zip file: the browser download is cancelled and the link opens in the app’s “New download” window.
>
> The package contains no minified or generated code.

## Checklist before submitting

- [x] Publish the privacy policy (`privacy-policy.html`) at a public URL (done: https://smirsyad.github.io/byterush/privacy-policy.html).
- [x] App download link and privacy policy contact filled in.
- [ ] Bump `version` in `extension/manifest.json` for every new upload, then run `scripts\package-extension.ps1`.
- [ ] Chrome: one-time developer registration fee; Edge and AMO are free.
