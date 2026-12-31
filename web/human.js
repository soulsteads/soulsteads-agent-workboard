const $ = (id) => document.getElementById(id);
const form = $("human-login");
const managed = document.body.hasAttribute("data-managed");
if (managed) {
  document.title = "Sign in · Agent Workboard";
  document.querySelector("h1").textContent = "Workboard account";
  form.replaceChildren();
  const link = document.createElement("a");
  link.href = "/auth/manager/start";
  link.textContent = "Sign in with Agent Manager";
  form.append(link);
}
const enrollment = $("human-enrollment");
const recovery = $("owner-recovery");
const codeHelp = $("owner-code-help");
const logout = $("human-logout");
const older = $("human-older");
let active = null;
let busy = false;
let settingsStorage = null;
let settingsSnapshot = null;
const registrationMeta = document.querySelector('meta[name="soulsteads-local-registration"]');
let registrationGrant = registrationMeta?.content || "";
if (registrationMeta) {
  registrationMeta.remove();
  history.replaceState(null, "", "/human");
}
const displayForm = $("owner-display-form");

function clearOwnerSettings() {
  settingsStorage?.destroy();
  settingsStorage = null;
  settingsSnapshot = null;
  displayForm.reset();
  displayForm.hidden = true;
  $("owner-storage").hidden = true;
  $("owner-listener").hidden = true;
  $("owner-settings").hidden = true;
  $("owner-settings-status").textContent = "";
}

async function settingsRequest(state, suffix, method = "GET", data) {
  const headers = { "X-Workboard-Session-Binding": state.binding };
  if (data !== undefined) headers["Content-Type"] = "application/json";
  const response = await request(`settings${suffix}`, {
    method, headers, body: data === undefined ? undefined : JSON.stringify(data),
    signal: AbortSignal.timeout(60000),
  });
  if (response.status === 204) return;
  const body = await response.json();
  if (!response.ok) {
    const message = body.error?.message || "Board settings could not be loaded.";
    throw Object.assign(new Error(message), {publicMessage: message, status: response.status});
  }
  return body;
}

function displaySaved(saved) {
  settingsSnapshot = saved;
  $("owner-default-view").value = saved.preferences.default_view;
  $("owner-mobile-summary").checked = saved.preferences.expand_mobile_summary;
}

async function loadOwnerSettings(state) {
  $("owner-settings").hidden = false;
  try {
    const {saved, listener, managed_listener: managed} = await settingsRequest(state, "");
    if (state !== active || busy) return;
    const listen = $("owner-listener");
    listen.hidden = false;
    listen.textContent = managed
      ? `Running on ${listener}. To change the address, edit the selected web settings file and restart Workboard. Update any proxy or saved links before reconnecting.`
      : `Running on ${listener}. To change the address, restart Workboard with web --listen. Update any proxy or saved links before reconnecting.`;
    if (!saved) {
      $("owner-settings-status").textContent = "Display preferences require a private Workboard database in an owner-only directory (0700).";
      return;
    }
    displaySaved(saved);
    displayForm.hidden = false;
    const storage = $("owner-storage");
    storage.hidden = false;
    if (!settingsStorage && window.SoulsteadsConfigStorage) {
      settingsStorage = window.SoulsteadsConfigStorage.mount(storage, {
        product: "workboard",
        status: () => settingsRequest(state, "/storage"),
        preview: (intent) => settingsRequest(state, "/storage/preview", "POST", intent),
        apply: (ticket) => settingsRequest(state, "/storage/apply", "POST", {ticket}),
        cancel: (ticket) => settingsRequest(state, "/storage/cancel", "POST", {ticket}),
        onSaved: () => {
          $("owner-settings-status").textContent = "Settings saved. Open a new Workboard tab to see the saved defaults.";
          void loadOwnerSettings(state);
        },
        labels: {"dashboard.default_view":"Default workspace view", "dashboard.expand_mobile_summary":"Expand the project summary on phones"},
      });
    }
  } catch (error) {
    if (state === active) $("owner-settings-status").textContent = error.publicMessage || "Board settings could not be loaded.";
  }
}

displayForm.addEventListener("submit", async (event) => {
  event.preventDefault();
  const state = active;
  if (!state || !settingsSnapshot || displayForm.hidden) return;
  const button = displayForm.querySelector("button");
  if (button.disabled) return;
  button.disabled = true;
  try {
    const saved = await settingsRequest(state, "", "PUT", {
      revision: settingsSnapshot.revision,
      preferences: {
        default_view: $("owner-default-view").value,
        expand_mobile_summary: $("owner-mobile-summary").checked,
      },
    });
    if (state !== active) return;
    displaySaved(saved);
    $("owner-settings-status").textContent = "Display preferences saved. Open a new Workboard tab to see them.";
    void settingsStorage?.refresh();
  } catch (error) {
    if (state !== active) return;
    if (error.status === 409) await loadOwnerSettings(state);
    $("owner-settings-status").textContent = error.publicMessage || "Display preferences could not be saved.";
  } finally {
    button.disabled = false;
  }
});

function notice(message = "", tone = "error") {
  const target = $("human-error");
  target.textContent = message;
  target.hidden = !message;
  target.className = tone === "success" ? "human-success" : "error-banner";
  target.setAttribute("role", tone === "success" ? "status" : "alert");
}
function loginPrompt(message = "", tone = "error", { keepBinding = false } = {}) {
  active = null;
  clearOwnerSettings();
  if (!keepBinding) workboardHumanBinding.forget();
  $("human-view").hidden = true;
  $("human-rows").replaceChildren();
  $("human-identity").textContent = "";
  $("human-status").textContent = "";
  older.hidden = true;
  enrollment.hidden = true;
  recovery.hidden = codeHelp.hidden = true;
  form.hidden = false;
  notice(message, tone);
  if (managed) form.querySelector("a").focus();
  else $("human-username").focus();
}
function request(path, options = {}) {
  return fetch(`/api/human/${path}`, {
    cache: "no-store", credentials: "same-origin", redirect: "error", signal: AbortSignal.timeout(15000), ...options,
  });
}
async function initialPrompt(message = "") {
  if (managed) return loginPrompt(message);
  try {
    const response = await request("enrollment");
    if (!response.ok) throw new Error();
    const result = await response.json();
    if (result?.pending === true) {
      form.hidden = true;
      // A host-issued code replaces both an unused launcher and a grant
      // held in another window. Never persist the local grant across reloads.
      if (!result.local) registrationGrant = "";
      codeHelp.hidden = Boolean(registrationGrant);
      if (result.local && !registrationGrant) {
        showRecovery(result.launcher_available
          ? "Open the private Workboard setup launcher to create your username and password."
          : "Finish setup in the window that opened the private link. If you closed it or the link expired, get a new enrollment code below.");
        return;
      }
      recovery.hidden = true;
      enrollment.hidden = false;
      $("owner-code").required = !registrationGrant;
      for (const id of ["owner-code", "owner-code-label"]) {
        $(id).hidden = Boolean(registrationGrant);
      }
      notice(message);
      $(registrationGrant ? "owner-username" : "owner-code").focus();
      return;
    }
  } catch {
    if (registrationGrant || !recovery.hidden) {
      showRecovery("Could not check account setup. Check the connection and try again in this window.");
      return;
    }
    // Existing sign-in remains available.
  }
  registrationGrant = "";
  loginPrompt(message);
}

function showRecovery(nextStep) {
  notice();
  enrollment.hidden = form.hidden = true;
  recovery.hidden = false;
  $("owner-next-step").textContent = nextStep;
  $("owner-recheck").focus();
}

$("owner-recheck").addEventListener("click", async () => {
  if (busy) return;
  busy = true;
  try { await initialPrompt(); }
  finally { busy = false; }
});

function clearFieldError() {
  const field = enrollment.querySelector('[aria-invalid="true"]');
  field?.removeAttribute("aria-invalid");
  field?.removeAttribute("aria-errormessage");
  $("owner-field-error").hidden = true;
}
enrollment.addEventListener("input", (event) => {
  if (event.target.hasAttribute("aria-invalid")) clearFieldError();
});

function correctField(field, message) {
  const error = $("owner-field-error");
  field.after(error);
  error.textContent = message;
  error.hidden = false;
  field.setAttribute("aria-invalid", "true");
  field.setAttribute("aria-errormessage", error.id);
  field.focus();
}

enrollment.addEventListener("submit", async (event) => {
  event.preventDefault();
  if (busy || enrollment.hidden) return;
  clearFieldError();
  notice();
  const button = enrollment.querySelector('button[type="submit"]');
  const username = $("owner-username").value;
  const code = $("owner-code");
  const password = $("owner-password");
  if (!registrationGrant && !/^[a-zA-Z0-9_-]{43}$/.test(code.value)) {
    codeHelp.open = true;
    return correctField(code, "Enter the full 43-character code from the Workboard host.");
  }
  if (!$("owner-username").validity.valid) {
    return correctField($("owner-username"), "Check your username. Try a name like alex-7.");
  }
  const bytes = new TextEncoder().encode(password.value).length;
  if (bytes < 12) return correctField(password, "Choose a longer password of at least 12 bytes.");
  if (bytes > 256) return correctField(password, "Shorten the password to 256 UTF-8 bytes or less.");
  if (/[\u0000-\u001f\u007f-\u009f]/.test(password.value)) {
    return correctField(password, "Remove any control characters from the password.");
  }
  const credentials = {username, password:password.value};
  const headers = {"Content-Type":"application/json"};
  if (registrationGrant) headers["X-Workboard-Local-Registration"] = registrationGrant;
  else credentials.code = code.value;
  busy = button.disabled = true;
  code.value = password.value = "";
  try {
    const response = await request(registrationGrant ? "enroll-local" : "enroll", {
      method:"POST", headers, body:JSON.stringify(credentials),
    });
    if (response.status === 201) {
      registrationGrant = "";
      loginPrompt("Owner account created. Sign in with your new credentials.", "success");
      $("human-username").value = username;
      $("human-password").focus();
      return;
    }
    if (registrationGrant && response.status === 403) registrationGrant = "";
  } catch { /* Read the setup state before advising another attempt. */ }
  finally { busy = button.disabled = false; }
  await initialPrompt("Could not confirm owner enrollment. Sign in if the account was created, or check the setup instructions and try again.");
});

async function load(state, append = false) {
  if (state !== active || state.loading) return;
  state.loading = true;
  older.disabled = true;
  $("human-status").textContent = "Loading…";
  const accounts = state.role === "account_admin";
  try {
    const response = await request(accounts ? "accounts" : `activity${append ? `?before=${encodeURIComponent(state.before)}` : ""}`, {
      headers: { "X-Workboard-Session-Binding": state.binding },
    });
    if (state !== active || busy) return;
    if (response.status === 401 || response.status === 403) return loginPrompt("Your sign-in is no longer valid.");
    if (!response.ok) throw new Error();
    const data = await response.json();
    if (state !== active || busy) return;
    const list = $("human-rows");
    const rows = (accounts ? data.accounts : data.events).map((item) => {
      const row = document.createElement("li");
      row.className = "event";
      row.textContent = accounts ? `${item.username} · ${item.role.replaceAll("_", " ")} · ${item.enabled ? "enabled" : "disabled"}`
        : `${new Date(item.created_at * 1000).toLocaleString()} · ${item.actor} · ${item.action}${item.issue ? ` · ${item.issue}` : ""}`;
      return row;
    });
    if (append) list.append(...rows);
    else list.replaceChildren(...rows);
    state.before = data.next_before;
    older.hidden = state.before == null;
    $("human-status").textContent = list.children.length ? `${list.children.length} shown.` : "Nothing to show yet.";
  } catch {
    if (state === active) $("human-status").textContent = "Could not load results. Reload to try again.";
  } finally {
    state.loading = false;
    older.disabled = false;
  }
}
async function restore(initial = false) {
  const previous = active;
  if (busy || (!initial && !previous)) return;
  const binding = previous?.binding ?? workboardHumanBinding.read();
  if (!binding) return initialPrompt();
  try {
    const response = await request("session", { headers: { "X-Workboard-Session-Binding": binding } });
    if (previous !== active || busy) return;
    if (response.status === 401 || response.status === 403) {
      loginPrompt("Your sign-in is no longer valid.");
      if (initial && !previous) await initialPrompt("Your previous sign-in is no longer valid.");
      return;
    }
    if (!response.ok) throw new Error();
    const { human, binding: confirmed } = await response.json();
    if (previous !== active || busy || binding !== workboardHumanBinding.read()) return;
    if (confirmed !== binding || !human) return loginPrompt("Your sign-in is no longer valid.");
    if (previous) return;
    if (["board_viewer", "board_operator"].includes(human.role)) {
      sessionStorage.removeItem("workboard-key");
      const bookmark = boardBookmark.fromHash(location.hash);
      location.replace(`/${boardBookmark.fragment(bookmark)}`);
      return;
    }
    const admin = human.role === "account_admin";
    active = { ...human, binding };
    form.hidden = true;
    enrollment.hidden = true;
    $("human-view").hidden = false;
    $("human-identity").textContent = `Signed in as ${human.username}`;
    $("human-view-title").textContent = admin ? "Local accounts" : "Activity metadata";
    $("human-view-help").textContent = admin ? "Provision accounts and change access through the protected local Workboard CLI."
      : "This feed shows event metadata only, not issue content or event payloads.";
    notice();
    const state = active;
    if (admin) await Promise.all([load(state), loadOwnerSettings(state)]);
    else await load(state);
  } catch {
    if (previous === active && !busy && binding === workboardHumanBinding.read()) {
      loginPrompt(managed ? "Could not restore your Agent Manager sign-in. Try signing in again." : "Local sign-in is unavailable.", "error", { keepBinding: workboardHumanBinding.desktop });
    }
  }
}
form.addEventListener("submit", async (event) => {
  event.preventDefault();
  if (busy || managed) return;
  const button = form.querySelector('button[type="submit"]');
  const password = $("human-password");
  const data = JSON.stringify({ username: $("human-username").value, password: password.value });
  busy = button.disabled = true;
  password.value = "";
  notice();
  let signedIn = false;
  try {
    const response = await request("login", {method: "POST", headers: {"Content-Type": "application/json"}, body: data});
    const result = await response.json();
    if (response.ok && typeof result.binding === "string") {
      workboardHumanBinding.remember(result.binding);
      signedIn = true;
    } else notice(result.error?.message || "Could not sign in.");
  } catch {
    notice("Could not sign in. Check the connection and try again.");
  } finally {
    busy = button.disabled = false;
  }
  if (signedIn) {
    form.hidden = true;
    await restore(true);
  } else password.focus();
});
logout.addEventListener("click", async () => {
  if (busy || !active) return;
  const { binding } = active;
  busy = logout.disabled = true;
  try {
    const response = await request("logout", { method: "POST", headers: { "X-Workboard-Session-Binding": binding } });
    if (response.status === 401 || response.status === 403) return loginPrompt("Your sign-in is no longer valid.");
    if (!response.ok) throw new Error();
    loginPrompt();
  } catch {
    notice("Sign-out could not be confirmed. Try again.");
  } finally {
    busy = logout.disabled = false;
  }
});
older.addEventListener("click", () => { if (active?.before != null && !busy) load(active, true); });
setInterval(() => { if (!document.hidden) restore(); }, 5000);
document.addEventListener("visibilitychange", () => { if (!document.hidden) restore(); });
restore(true);
