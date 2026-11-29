"use strict";

const $ = (id) => document.getElementById(id);
let savedTimer = 0;
let toastTimer = 0;

function toast(text, kind = "ok") {
  const el = $("toast");
  el.textContent = text;
  el.className = `toast ${kind}`;
  void el.offsetWidth;
  el.classList.add("show");
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => el.classList.remove("show"), 2600);
}

function flashSaved() {
  $("saved").classList.add("show");
  clearTimeout(savedTimer);
  savedTimer = setTimeout(() => $("saved").classList.remove("show"), 1400);
}

async function refreshStatus() {
  const s = await BR.settings();
  const el = $("status");
  el.className = "status pending";
  el.querySelector(".label").textContent = "Checking…";
  const info = await BR.ping(s.port);
  el.className = `status ${info ? "online" : "offline"}`;
  el.querySelector(".label").textContent = info ? `Connected · v${info.version || "?"}` : "App not running";
  return info;
}

async function save(patch) {
  await chrome.storage.local.set(patch);
  flashSaved();
}

function bindSwitch(id) {
  $(id).addEventListener("click", () => {
    const on = $(id).getAttribute("aria-checked") !== "true";
    $(id).setAttribute("aria-checked", String(on));
    save({ [id]: on });
  });
}

function bindText(id, parse = (v) => v) {
  let timer = 0;
  $(id).addEventListener("input", () => {
    clearTimeout(timer);
    timer = setTimeout(() => save({ [id]: parse($(id).value) }), 400);
  });
}

async function init() {
  const s = await BR.settings();
  $("port").value = s.port;
  $("extensions").value = s.extensions;
  $("largerThanMB").value = s.largerThanMB;
  $("excludedHosts").value = s.excludedHosts;
  $("capture").setAttribute("aria-checked", String(s.capture));
  $("sendCookies").setAttribute("aria-checked", String(s.sendCookies));

  bindSwitch("capture");
  bindSwitch("sendCookies");
  bindText("extensions");
  bindText("excludedHosts");
  bindText("largerThanMB", (v) => Math.max(0, Number(v) || 0));
  $("port").addEventListener("change", async () => {
    const p = Number($("port").value);
    if (!Number.isInteger(p) || p < 1024 || p > 65535) {
      $("port").classList.remove("shake");
      void $("port").offsetWidth;
      $("port").classList.add("shake");
      return;
    }
    await save({ port: p });
    refreshStatus();
  });
  $("test").addEventListener("click", async () => {
    const info = await refreshStatus();
    toast(info ? `ByteRush v${info.version} is reachable` : "No answer. Is the app running with integration enabled?", info ? "ok" : "err");
  });

  refreshStatus();
}

init();
