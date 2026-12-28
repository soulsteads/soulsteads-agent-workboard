"use strict";

const workboardHumanBinding = (() => {
  const tabKey = "workboard-human-binding";
  const profileKey = "workboard-desktop-human-binding";
  const validBinding = /^[A-Za-z0-9_-]{43}$/;
  // This marker selects a storage policy. The server still checks the
  // HttpOnly cookie and the supplied binding on every account request.
  const desktop = window.top === window &&
    location.protocol === "http:" && location.hostname === "127.0.0.1" && Number(location.port) >= 1024 &&
    /\bLinux\b/.test(navigator.userAgent) && navigator.userAgent.endsWith(" SoulsteadsDesktop/workboard") &&
    !document.querySelector('meta[name="workboard-manager-login"]');

  function read() {
    const pinned = sessionStorage.getItem(tabKey);
    if (pinned !== null || !desktop) return pinned;
    let binding = "";
    try {
      const saved = localStorage.getItem(profileKey);
      if (validBinding.test(saved ?? "")) binding = saved;
    } catch {
      // The browser can deny profile storage; the tab still works normally.
    }
    // Pin even an empty result so an already-open window cannot adopt a
    // sign-in made by a different window.
    sessionStorage.setItem(tabKey, binding);
    return binding;
  }

  function remember(binding) {
    sessionStorage.setItem(tabKey, binding);
    if (!desktop || !validBinding.test(binding)) return;
    try {
      localStorage.setItem(profileKey, binding);
    } catch {
      // The current tab retains its binding when profile storage is unavailable.
    }
  }

  function clearTab() {
    if (desktop) sessionStorage.setItem(tabKey, "");
    else sessionStorage.removeItem(tabKey);
  }

  function forget() {
    const prior = sessionStorage.getItem(tabKey);
    clearTab();
    if (!desktop || !prior) return;
    try {
      if (localStorage.getItem(profileKey) === prior) localStorage.removeItem(profileKey);
    } catch {
      // Session validity is still enforced by the server.
    }
  }

  return { desktop, read, remember, clearTab, forget };
})();
