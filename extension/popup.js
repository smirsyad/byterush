"use strict";

const $ = (id) => document.getElementById(id);
let online = false;
let activeTab = null;
let toastTimer = 0;

function toast(text, kind = "ok") {
  const el = $("toast");
  el.textContent = text;
  el.className = `toast ${kind}`;
  void el.offsetWidth; // restart the transition
  el.classList.add("show");
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => el.classList.remove("show"), 2400);
}

function shake(el) {
  el.classList.remove("shake");
  void el.offsetWidth;
  el.classList.add("shake");
}

function setStatus(info, port) {
  online = !!info;
  const el = $("status");
  el.className = `status ${online ? "online" : "offline"}`;
  el.querySelector(".label").textContent = online ? "Connected" : "Not running";
  el.title = online ? `ByteRush ${info.version || ""} on port ${port}` : `Nothing answered on 127.0.0.1:${port}`;
  document.body.classList.toggle("is-offline", !online);
  $("version").textContent = online && info.version ? `ByteRush v${info.version}` : "ByteRush";
  $("sendBtn").disabled = !online;
  $("grab").disabled = !online;
}

function setCapture(on) {
  $("capture").setAttribute("aria-checked", String(on));
}

async function init() {
  const s = await BR.settings();
  setCapture(s.capture);
  [activeTab] = await chrome.tabs.query({ active: true, currentWindow: true });
  setStatus(await BR.ping(s.port), s.port);
  $("link").focus();
}

$("capture").addEventListener("click", async () => {
  const on = $("capture").getAttribute("aria-checked") !== "true";
  setCapture(on);
  await chrome.storage.local.set({ capture: on });
  toast(on ? "Downloads will go to ByteRush" : "Browser keeps its downloads");
});

$("sendForm").addEventListener("submit", async (e) => {
  e.preventDefault();
  const input = $("link");
  const url = input.value.trim();
  if (!/^https?:\/\/\S+$/i.test(url)) {
    shake(input);
    input.focus();
    return;
  }
  const btn = $("sendBtn");
  btn.disabled = true;
  const res = await BR.send({ urls: [url], referrer: activeTab && activeTab.url });
  btn.disabled = !online;
  if (res.ok) {
    btn.classList.add("done");
    input.value = "";
    toast("Sent. Confirm it in ByteRush");
    setTimeout(() => btn.classList.remove("done"), 1600);
  } else {
    shake(input);
    toast(res.error, "err");
  }
});

$("grab").addEventListener("click", async () => {
  if (!activeTab || activeTab.id === undefined) return;
  const btn = $("grab");
  btn.disabled = true;
  $("grabCount").textContent = "Scanning…";
  const links = (await chrome.runtime.sendMessage({ type: "grab", tabId: activeTab.id })) || [];
  $("grabCount").textContent = links.length ? `${links.length} found` : "";
  if (!links.length) {
    shake(btn);
    toast("No downloadable links on this page", "err");
    btn.disabled = !online;
    return;
  }
  const res = await chrome.runtime.sendMessage({ type: "send", urls: links, referrer: activeTab.url, tabId: activeTab.id });
  btn.disabled = !online;
  toast(res && res.ok ? `Sent ${links.length} link${links.length > 1 ? "s" : ""} to ByteRush` : (res && res.error) || "Failed", res && res.ok ? "ok" : "err");
});

$("openOptions").addEventListener("click", () => chrome.runtime.openOptionsPage());

init();
