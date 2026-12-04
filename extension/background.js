/* ByteRush background: captures browser downloads and adds context-menu actions. */
"use strict";

if (typeof BR === "undefined" && typeof importScripts === "function") {
  importScripts("shared.js"); // Chrome service worker; Firefox loads shared.js via the manifest
}

// URLs we hand back to the browser (app offline or refused) must not be captured again.
const passThrough = new Map();
const PASS_MS = 15000;

function markPassThrough(url) {
  passThrough.set(url, Date.now() + PASS_MS);
}

function isPassThrough(url) {
  const until = passThrough.get(url);
  if (!until) return false;
  if (until < Date.now()) {
    passThrough.delete(url);
    return false;
  }
  return true;
}

async function flashBadge(text, color) {
  try {
    await chrome.action.setBadgeBackgroundColor({ color });
    await chrome.action.setBadgeText({ text });
    setTimeout(() => chrome.action.setBadgeText({ text: "" }), 2500);
  } catch {}
}

function notify(title, message) {
  try {
    chrome.notifications.create({
      type: "basic",
      iconUrl: chrome.runtime.getURL("icons/icon-128.png"),
      title,
      message,
    });
  } catch {}
}

async function handoff(urls, { name, referrer, tabId } = {}) {
  // Links from a known page: look on that page for the checksum it publishes for each file.
  let checksum = null;
  let checksums = null;
  if (urls.length && tabId !== undefined && tabId >= 0) {
    const found = await pageChecksums(tabId, urls, urls.length === 1 ? name : null).catch(() => ({}));
    if (urls.length === 1) checksum = found[urls[0]] || null;
    else checksums = found;
  }
  const res = await BR.send({ urls, name, referrer, checksum, checksums });
  if (res.ok) {
    flashBadge("✓", "#5B7CFF");
  } else {
    flashBadge("!", "#EF4444");
    notify("ByteRush", res.error === "ByteRush is not running" ? "Start the ByteRush app, then try again." : res.error);
  }
  return res;
}

// ---------------------------------------------------------------------------
// Download capture
// ---------------------------------------------------------------------------

const handled = new Set();

/** Whether ByteRush should take this download over (rules match and the app is running). */
async function shouldTake(item) {
  if (handled.has(item.id)) return false;
  handled.add(item.id);
  setTimeout(() => handled.delete(item.id), 60000);

  const s = await BR.settings();
  const url = item.finalUrl || item.url;
  if (!s.capture || isPassThrough(url) || !BR.shouldCapture(item, s)) return false;
  // Only take over when the app is actually there; otherwise the browser keeps the download.
  return BR.ping(s.port, 900);
}

async function takeOver(item) {
  const url = item.finalUrl || item.url;
  try {
    await chrome.downloads.cancel(item.id);
    await chrome.downloads.erase({ id: item.id });
  } catch {}

  const tabId = await tabFor(item.referrer);
  const res = await handoff([url], { name: BR.baseName(item.filename), referrer: item.referrer, tabId });
  if (!res.ok) {
    // Give the download back to the browser so nothing is lost.
    markPassThrough(url);
    chrome.downloads.download({ url }).catch(() => {});
  }
}

if (chrome.downloads.onDeterminingFilename) {
  // Chromium: by now the file name, size and type are known, so the rules can be precise.
  // The download waits for the decision (the listener returns true): a download ByteRush
  // takes is cancelled before the browser starts saving it, and `suggest` is only called for
  // one the browser keeps. Calling `suggest` for a download that is no longer in progress
  // (cancelled, failed, or taken over) makes Chromium log "Unchecked runtime.lastError:
  // Download must be in progress", which an extension can't catch.
  chrome.downloads.onDeterminingFilename.addListener((item, suggest) => {
    shouldTake(item)
      .catch(() => false)
      .then(async (take) => {
        if (take) return takeOver(item);
        const [now] = await chrome.downloads.search({ id: item.id }).catch(() => []);
        if (now && now.state === "in_progress") suggest();
      });
    return true;
  });
} else {
  // Firefox
  chrome.downloads.onCreated.addListener(async (item) => {
    if (await shouldTake(item).catch(() => false)) takeOver(item);
  });
}

// ---------------------------------------------------------------------------
// Context menus
// ---------------------------------------------------------------------------

// onInstalled and onStartup can both fire in one start (Helium and some other Chromium builds
// do), and two overlapping rebuilds would each clear the menu and then both create the items:
// "duplicate id" errors. Rebuilds are queued one after another, and any leftover duplicate is
// ignored rather than reported as an unchecked error.
let menusQueue = Promise.resolve();
const MENUS = [
  { id: "br-link", title: "Download link with ByteRush", contexts: ["link"] },
  { id: "br-media", title: "Download media with ByteRush", contexts: ["image", "video", "audio"] },
  { id: "br-all", title: "Download all links on this page…", contexts: ["page"] },
];

function createMenus() {
  menusQueue = menusQueue.then(
    () =>
      new Promise((resolve) => {
        chrome.contextMenus.removeAll(() => {
          void chrome.runtime.lastError;
          let left = MENUS.length;
          for (const m of MENUS) {
            chrome.contextMenus.create(m, () => {
              void chrome.runtime.lastError;
              if (--left === 0) resolve();
            });
          }
        });
      })
  );
}

chrome.runtime.onInstalled.addListener(createMenus);
if (chrome.runtime.onStartup) chrome.runtime.onStartup.addListener(createMenus);

chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  const referrer = info.pageUrl || (tab && tab.url);
  if (info.menuItemId === "br-link" && info.linkUrl) {
    handoff([info.linkUrl], { referrer, tabId: tab && tab.id });
  } else if (info.menuItemId === "br-media" && info.srcUrl) {
    handoff([info.srcUrl], { referrer });
  } else if (info.menuItemId === "br-all" && tab && tab.id !== undefined) {
    const links = await grabLinks(tab.id);
    if (!links.length) {
      notify("ByteRush", "No downloadable links found on this page.");
      return;
    }
    handoff(links, { referrer, tabId: tab.id });
  }
});

// ---------------------------------------------------------------------------
// Checksums shown on the download page
// ---------------------------------------------------------------------------

/** The tab showing `pageUrl` (a captured download's referrer), if one is open. */
async function tabFor(pageUrl) {
  if (!pageUrl) return undefined;
  try {
    const tabs = await chrome.tabs.query({});
    const exact = tabs.filter((t) => t.url === pageUrl);
    const t = exact.find((t) => t.active) || exact[0];
    return t ? t.id : undefined;
  } catch {
    return undefined;
  }
}

/**
 * Looks on the page in `tabId` for checksums that clearly belong to the files at `linkUrls`
 * (`fileName`: the name of a single link's file, if known). For each link: one next to the link
 * itself (in its table row, list item or a small block around it), or on a line that names the
 * file. Several different hashes there means it can't tell which one is this file's, so that
 * link gets none; so does a hash found for two different links. Only the hashes come back
 * ({link: hash}); the page's text stays in the page.
 */
async function pageChecksums(tabId, linkUrls, fileName) {
  const run = chrome.scripting.executeScript({
    target: { tabId },
    args: [linkUrls.slice(0, 500), fileName || ""],
    func: (linkUrls, fileName) => {
      const pageText = document.body.innerText || "";
      const pageLines = pageText.split("\n");
      const anchorsAll = [...document.querySelectorAll("a[href]")];
      const one = (linkUrl, fileName) => {
      const HEX = /\b(?:[0-9a-f]{128}|[0-9a-f]{64}|[0-9a-f]{40}|[0-9a-f]{32})\b/gi;
      const strip = (u) => u.split(/[?#]/)[0];
      const lastPart = (u) => {
        try {
          return decodeURIComponent(strip(u).split("/").pop() || "");
        } catch {
          return "";
        }
      };
      const name = fileName || lastPart(linkUrl);
      const hashes = (text) => [...new Set((text.match(HEX) || []).map((h) => h.toLowerCase()))];
      // The strongest kind of hash found, if there is exactly one of it; null if none; false
      // if several (ambiguous).
      const pick = (list) => {
        for (const len of [128, 64, 40, 32]) {
          const of = list.filter((h) => h.length === len);
          if (of.length === 1) return of[0];
          if (of.length > 1) return false;
        }
        return null;
      };
      // 1. Next to the link.
      const lower = name.toLowerCase();
      const anchors = anchorsAll.filter((a) => {
        const href = strip(a.href);
        return href === strip(linkUrl) || (lower && lastPart(href).toLowerCase() === lower);
      });
      for (const a of anchors) {
        let el = a;
        for (let depth = 0; depth < 5 && el && el !== document.body; depth++) {
          const text = el.innerText || "";
          if (text.length > 4000) break;
          const found = pick(hashes(text));
          if (found) return found;
          if (found === false) break;
          el = el.parentElement;
        }
      }
      // 2. A line naming the file (a checksum listing, or a table row's text).
      if (lower) {
        const esc = lower.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
        const named = new RegExp("(^|[^\\w.-])" + esc + "($|[^\\w.-])", "i");
        const lines = pageLines.filter((l) => named.test(l));
        const found = pick([...new Set(lines.flatMap(hashes))]);
        if (found) return found;
      }
      return null;
      };
      const out = {};
      const owners = {};
      for (const u of linkUrls) {
        const h = one(u, linkUrls.length === 1 ? fileName : "");
        if (!h) continue;
        out[u] = h;
        (owners[h] = owners[h] || []).push(u);
      }
      // One hash next to two different files belongs to neither for sure.
      for (const [h, us] of Object.entries(owners)) {
        if (us.length > 1) us.forEach((u) => delete out[u]);
      }
      return out;
    },
  });
  const timeout = new Promise((resolve) => setTimeout(() => resolve(null), linkUrls.length > 1 ? 4000 : 1500));
  const result = await Promise.race([run, timeout]);
  const found = Array.isArray(result) && result[0] ? result[0].result : null;
  return found && typeof found === "object" ? found : {};
}

// ---------------------------------------------------------------------------
// Videos the page plays (popup)
// ---------------------------------------------------------------------------

/**
 * The video files the page in `tabId` plays or has loaded, in every frame: <video> and
 * <source> addresses, and media files in the page's resource list. Streams (blob: players,
 * .m3u8/.mpd playlists) can't be downloaded as one file yet, so they're only counted.
 * Returns {videos: [{url, title}], streamed}.
 */
async function pageVideos(tabId) {
  let results = [];
  try {
    results = await chrome.scripting.executeScript({
      target: { tabId, allFrames: true },
      func: () => {
        const FILE = /\.(mp4|m4v|webm|mov|mkv|ogv)(?:[?#]|$)/i;
        const STREAM = /\.(m3u8|mpd)(?:[?#]|$)/i;
        const found = new Set();
        let streamed = false;
        const add = (u) => {
          if (!u) return;
          if (u.startsWith("blob:") || STREAM.test(u)) {
            streamed = true;
            return;
          }
          if (/^https?:\/\//i.test(u)) found.add(u.split("#")[0]);
        };
        document.querySelectorAll("video").forEach((v) => {
          add(v.currentSrc || v.src);
          v.querySelectorAll("source[src]").forEach((s) => add(s.src));
        });
        for (const e of performance.getEntriesByType("resource")) {
          if (FILE.test(e.name) || STREAM.test(e.name)) add(e.name);
        }
        return { videos: [...found], streamed, title: document.title || "" };
      },
    });
  } catch {
    return { videos: [], streamed: false };
  }
  const videos = new Map();
  let streamed = false;
  for (const r of results || []) {
    const v = r && r.result;
    if (!v) continue;
    streamed = streamed || v.streamed;
    for (const url of v.videos) if (!videos.has(url)) videos.set(url, v.title);
  }
  return { videos: [...videos].slice(0, 20).map(([url, title]) => ({ url, title })), streamed };
}

// ---------------------------------------------------------------------------
// Page link collection (used by the context menu and the popup)
// ---------------------------------------------------------------------------

async function grabLinks(tabId) {
  const s = await BR.settings();
  let found = [];
  try {
    const [result] = await chrome.scripting.executeScript({
      target: { tabId },
      func: () => {
        const out = new Set();
        document.querySelectorAll("a[href]").forEach((a) => out.add(a.href));
        document.querySelectorAll("video[src], audio[src], source[src]").forEach((m) => out.add(m.src));
        return [...out];
      },
    });
    found = (result && result.result) || [];
  } catch {
    return [];
  }
  const exts = new Set(BR.words(s.extensions));
  return found.filter((u) => /^https?:\/\//i.test(u) && exts.has(BR.extOf(u)));
}

chrome.runtime.onMessage.addListener((msg, _sender, reply) => {
  if (msg && msg.type === "grab") {
    grabLinks(msg.tabId).then(reply);
    return true; // async reply
  }
  if (msg && msg.type === "videos") {
    pageVideos(msg.tabId).then(reply);
    return true;
  }
  if (msg && msg.type === "send") {
    handoff(msg.urls, { name: msg.name, referrer: msg.referrer, tabId: msg.tabId }).then(reply);
    return true;
  }
  return false;
});
