# ByteRush privacy policy

**Effective date:** 29 November 2026

This policy covers the ByteRush browser extension and the ByteRush desktop app.

## Summary

ByteRush has no servers. The extension sends information only to the ByteRush app on your own computer, and the app uses it only to download the files you ask for. Nothing is sent to us or to anyone else, and nothing is sold or shared.

## What the extension handles

When you send a link to ByteRush (by clicking a captured download, using the right-click menu, or using the popup), the extension passes these to the ByteRush app on your computer through `http://127.0.0.1`:

- the link address and, when known, the file name;
- the address of the page the link came from (referrer);
- your browser’s user agent;
- the cookies of the site the link belongs to, only for a single link, and only when “Share the site’s cookies with ByteRush” is on (it can be turned off in the extension’s options).

When you choose “Download all links on this page…”, the extension reads the link addresses on that page and sends the ones matching your file types. It does not read anything else on the page.

The extension stores its settings in your browser’s local storage: the app port, whether capture is on, file types, the size threshold, excluded sites and the cookie-sharing choice.

## What the app does with it

The app uses the link, referrer, user agent and cookies only to download the file from the site it came from. Your download list and settings are saved on your computer in `%APPDATA%\ByteRush`. When a download finishes, the app deletes its cookies from that list.

## What we don’t do

- No analytics, telemetry, advertising or tracking.
- No accounts, and no data sent to the developer or third parties.
- No sale or transfer of data, and no use of data for anything other than your downloads.

## Your control

- Turn download capture or cookie sharing off at any time in the extension’s options.
- Add sites the extension should never capture from.
- Remove downloads, and their saved details, in the app at any time, or uninstall the extension and app to remove everything they stored.

## Changes

If this policy changes, the new version will be published at this address with a new effective date.

## Contact

Questions: open an issue at [github.com/smirsyad/byterush/issues](https://github.com/smirsyad/byterush/issues).
