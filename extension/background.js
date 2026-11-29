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

async function handoff(urls, { name, referrer } = {}) {
  const res = await BR.send({ urls, name, referrer });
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

  const res = await handoff([url], { name: BR.baseName(item.filename), referrer: item.referrer });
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

function createMenus() {
  chrome.contextMenus.removeAll(() => {
    chrome.contextMenus.create({ id: "br-link", title: "Download link with ByteRush", contexts: ["link"] });
    chrome.contextMenus.create({
      id: "br-media",
      title: "Download media with ByteRush",
      contexts: ["image", "video", "audio"],
    });
    chrome.contextMenus.create({ id: "br-all", title: "Download all links on this page…", contexts: ["page"] });
  });
}

chrome.runtime.onInstalled.addListener(createMenus);
if (chrome.runtime.onStartup) chrome.runtime.onStartup.addListener(createMenus);

chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  const referrer = info.pageUrl || (tab && tab.url);
  if (info.menuItemId === "br-link" && info.linkUrl) {
    handoff([info.linkUrl], { referrer });
  } else if (info.menuItemId === "br-media" && info.srcUrl) {
    handoff([info.srcUrl], { referrer });
  } else if (info.menuItemId === "br-all" && tab && tab.id !== undefined) {
    const links = await grabLinks(tab.id);
    if (!links.length) {
      notify("ByteRush", "No downloadable links found on this page.");
      return;
    }
    handoff(links, { referrer });
  }
});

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
  if (msg && msg.type === "send") {
    handoff(msg.urls, { referrer: msg.referrer }).then(reply);
    return true;
  }
  return false;
});
