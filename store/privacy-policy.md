# ByteRush privacy policy

**Effective date:** 1 December 2026

This policy covers the ByteRush browser extension and the ByteRush desktop app.

## Summary

ByteRush has no servers. The extension sends information only to the ByteRush app on your own computer, and the app uses it only to download the files you ask for. Apart from the downloads themselves, the app contacts the internet only to check GitHub for updates and to look for the checksums sites publish for your downloads; you can turn both off. Nothing about you is sent to us or to anyone else, and nothing is sold or shared.

## What the extension handles

When you send a link to ByteRush (by clicking a captured download, using the right-click menu, or using the popup), the extension passes these to the ByteRush app on your computer through `http://127.0.0.1`:

- the link address and, when known, the file name;
- the address of the page the link came from (referrer);
- your browser’s user agent;
- the cookies of the site the link belongs to, only for a single link, and only when “Share the site’s cookies with ByteRush” is on (it can be turned off in the extension’s options).

When you choose “Download all links on this page…”, the extension reads the link addresses on that page and sends the ones matching your file types. When it sends links from a page (a captured download, “Download link with ByteRush” or “Download all links on this page…”), it also looks on that page for the checksum shown next to each link or on a line naming its file, and sends only those checksums, so the app can check the finished files. It does not send anything else from the page. When you open the extension's popup on a web page, it looks at the addresses of the video files that page plays, to list them under “Videos on this page”; they stay in the popup unless you click Download, which sends that one address to the app.

The extension stores its settings in your browser’s local storage: the app port, whether capture is on, file types, the size threshold, excluded sites and the cookie-sharing choice.

## What the app does with it

The app uses the link, referrer, user agent and cookies only to download the file from the site it came from. Your download list and settings are saved on your computer in `%APPDATA%\ByteRush`. When a download finishes, the app deletes its cookies from that list.

The app also keeps, on your computer only:

- a count of how much you downloaded per day, shown on its usage page;
- if you turn on “Offer to download copied links”, a look at text you copy in other apps, to offer the links in it. The text is checked on your computer and not stored or sent anywhere.

If you use **Export** (Settings → General), the app writes your download list, queues, settings and usage counts to the file you choose. Downloads that haven’t finished may include their site cookies in that file, so keep it private.

## Finding checksums

When “Find checksums automatically” is on (Settings → General), the app looks for the checksum a download’s site publishes, so it can check the finished file:

- it reads checksum headers the server already sends with the download;
- it asks the download’s own server for a few standard checksum files in the same folder (for example `SHA256SUMS` or `file.iso.sha256`);
- for a file from a GitHub release, it asks GitHub’s API (`api.github.com`) for the checksum GitHub publishes for that file.

These requests go only to the server the download comes from, and to GitHub for GitHub downloads. They carry no cookies or browser headers, only the app’s name and version as the user agent. What they find is saved with the download on your computer.

## Update checks (GitHub)

The app’s releases are published on GitHub. For updates, the app contacts GitHub (`api.github.com` and `github.com`) only:

- to check for a newer version when it starts and once a day, when “Check for updates automatically” is on (Settings → About; you can turn it off);
- when you click **Changelog** in Settings → About, to show the release notes;
- when you click **Update now**, to download the new installer.

These requests carry only the app’s name and version (for example `ByteRush/0.2.2`) as the user agent. They contain nothing about you or your downloads, but like any web request they reach GitHub from your IP address, and GitHub’s own [privacy statement](https://docs.github.com/site-policy/privacy-policies/github-general-privacy-statement) applies to them.

## Virus scanning

If you turn on “Scan finished downloads”, the app asks Microsoft Defender on your computer to scan each finished file. ByteRush itself sends nothing anywhere for this. Microsoft Defender works according to your Windows security settings, which may include Microsoft’s cloud protection.

## What we don’t do

- No analytics, telemetry, advertising or tracking.
- No accounts, and no data about you sent to the developer or third parties (the update and checksum requests above carry only the app’s version).
- No sale or transfer of data, and no use of data for anything other than your downloads.

## Your control

- Turn download capture or cookie sharing off at any time in the extension’s options.
- Turn off update checks (Settings → About) and checksum lookups (Settings → General) in the app, and leave clipboard links and virus scanning off (Settings → General).
- Add sites the extension should never capture from.
- Remove downloads, and their saved details, in the app at any time, or uninstall the extension and app to remove everything they stored.

## Changes

If this policy changes, the new version will be published at this address with a new effective date.

## Contact

Questions: open an issue at [github.com/smirsyad/byterush/issues](https://github.com/smirsyad/byterush/issues).
