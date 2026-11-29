"use strict";
const byId = (id) => document.getElementById(id);
let session;

function signOut() {
  session?.controller.abort();
  session = undefined;
  byId("sign-in").reset();
  byId("sign-in").hidden = false;
  byId("load").disabled = false;
  byId("older").hidden = byId("disconnect").hidden = true;
  byId("events").replaceChildren();
  byId("status").textContent = "";
}

async function load(active) {
  byId("older").disabled = true;
  byId("status").textContent = "Loading activity…";
  try {
    const suffix = active.before == null ? "" : `?before=${encodeURIComponent(active.before)}`;
    const response = await fetch(`/api/admin/activity${suffix}`, {
      headers: { Authorization: `Bearer ${active.key}` },
      cache: "no-store", credentials: "omit", redirect: "error", signal: active.controller.signal,
    });
    if (response.status === 401) throw new Error("The activity key is invalid or access is disabled.");
    if (!response.ok) throw new Error("Could not load activity.");
    const data = await response.json();
    if (session !== active) return;
    for (const event of data.events) {
      const row = document.createElement("li");
      const timestamp = new Date(event.created_at * 1000).toLocaleString();
      row.textContent = `#${event.id} · ${timestamp} · ${event.actor} · ${event.action}${event.issue ? ` · ${event.issue}` : ""}`;
      byId("events").append(row);
    }
    active.before = data.next_before;
    byId("older").hidden = active.before == null;
    byId("sign-in").hidden = true;
    byId("disconnect").hidden = false;
    byId("status").textContent = `${byId("events").children.length} events shown.`;
  } catch (error) {
    if (session === active) {
      signOut();
      byId("status").textContent = error.message;
    }
  } finally {
    if (session === active) byId("older").disabled = false;
  }
}

byId("sign-in").addEventListener("submit", (event) => {
  event.preventDefault();
  if (session) return;
  const key = byId("key").value.trim();
  if (!/^wba_[a-f0-9]{64}$/.test(key)) {
    byId("status").textContent = "Enter an activity administrator key.";
    return;
  }
  session = { key, controller: new AbortController(), before: null };
  byId("load").disabled = true;
  byId("key").value = "";
  load(session);
});
byId("older").addEventListener("click", () => { if (session && session.before != null) load(session); });
byId("disconnect").addEventListener("click", () => { signOut(); byId("key").focus(); });
window.addEventListener("pagehide", signOut);
signOut();
