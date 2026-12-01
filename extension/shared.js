/* Shared helpers for the ByteRush extension (background, popup and options pages). */
"use strict";

const BR = {
  DEFAULTS: {
    port: 15160,
    capture: true,
    sendCookies: true,
    extensions:
      "zip rar 7z tar gz tgz bz2 xz zst iso img exe msi msix apk dmg pkg deb rpm appimage " +
      "mp4 mkv avi mov wmv webm m4v flv mp3 flac wav m4a aac ogg opus pdf epub torrent bin",
    largerThanMB: 25,
    excludedHosts: "",
  },

  async settings() {
    return chrome.storage.local.get(BR.DEFAULTS);
  },

  base(port) {
    return `http://127.0.0.1:${port}`;
  },

  /** Resolves to {app, version} when the ByteRush app is reachable, otherwise null. */
  async ping(port, timeoutMs = 1200) {
    const ctl = new AbortController();
    const timer = setTimeout(() => ctl.abort(), timeoutMs);
    try {
      const res = await fetch(`${BR.base(port)}/ping`, { signal: ctl.signal, cache: "no-store" });
      const json = await res.json();
      return json && json.app === "byterush" ? json : null;
    } catch {
      return null;
    } finally {
      clearTimeout(timer);
    }
  },

  /** Cookie header for `url` from the browser's cookie jar. */
  async cookieHeader(url) {
    try {
      const cookies = await chrome.cookies.getAll({ url });
      return cookies.map((c) => `${c.name}=${c.value}`).join("; ");
    } catch {
      return "";
    }
  },

  /**
   * Sends links to the app, which opens its "New download" dialog.
   * Returns {ok: true, accepted} or {ok: false, error}.
   */
  async send({ urls, name, referrer, checksum, checksums }) {
    const s = await BR.settings();
    const list = [...new Set(urls.filter((u) => /^https?:\/\//i.test(u)))];
    if (!list.length) return { ok: false, error: "No downloadable links" };
    const headers = { "user-agent": navigator.userAgent };
    if (referrer && /^https?:/i.test(referrer)) headers.referer = referrer;
    // Cookies only make sense for a single link (they belong to its site).
    if (s.sendCookies && list.length === 1) {
      const cookie = await BR.cookieHeader(list[0]);
      if (cookie) headers.cookie = cookie;
    }
    const body = { urls: list, headers };
    if (name && list.length === 1) body.name = name;
    // A checksum the download page shows for this file (see pageChecksum in background.js).
    if (checksum && list.length === 1) body.checksum = checksum;
    // Several links: each one's checksum from the page, where it could tell which is which.
    if (checksums && list.length > 1) {
      const own = Object.fromEntries(Object.entries(checksums).filter(([u, h]) => list.includes(u) && typeof h === "string"));
      if (Object.keys(own).length) body.checksums = own;
    }
    try {
      const res = await fetch(`${BR.base(s.port)}/add`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(body),
      });
      const json = await res.json().catch(() => ({}));
      return res.ok ? { ok: true, accepted: json.accepted ?? list.length } : { ok: false, error: json.error || `HTTP ${res.status}` };
    } catch {
      return { ok: false, error: "ByteRush is not running" };
    }
  },

  extOf(nameOrUrl) {
    let path = nameOrUrl || "";
    try {
      path = new URL(nameOrUrl).pathname;
    } catch {}
    const base = decodeURIComponent(path.split(/[\\/]/).pop() || "");
    const dot = base.lastIndexOf(".");
    return dot > 0 ? base.slice(dot + 1).toLowerCase() : "";
  },

  baseName(path) {
    return (path || "").split(/[\\/]/).pop() || "";
  },

  hostOf(url) {
    try {
      return new URL(url).hostname.toLowerCase();
    } catch {
      return "";
    }
  },

  words(text) {
    return (text || "").toLowerCase().split(/[\s,;]+/).map((w) => w.replace(/^\./, "")).filter(Boolean);
  },

  isExcluded(url, s) {
    const host = BR.hostOf(url);
    return BR.words(s.excludedHosts).some((h) => host === h || host.endsWith("." + h));
  },

  /** Should a browser download be handed to ByteRush? */
  shouldCapture(item, s) {
    const url = item.finalUrl || item.url || "";
    if (!/^https?:\/\//i.test(url)) return false; // blob:, data:, file: stay in the browser
    if (BR.isExcluded(url, s) || (item.referrer && BR.isExcluded(item.referrer, s))) return false;
    const exts = new Set(BR.words(s.extensions));
    const ext = BR.extOf(item.filename) || BR.extOf(url);
    if (ext && exts.has(ext)) return true;
    const size = item.fileSize > 0 ? item.fileSize : item.totalBytes;
    return s.largerThanMB > 0 && size > 0 && size >= s.largerThanMB * 1024 * 1024;
  },
};

if (typeof self !== "undefined") self.BR = BR;
