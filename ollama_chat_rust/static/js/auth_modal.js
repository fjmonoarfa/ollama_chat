/** Login screen overlay, SSO BPS OIDC trigger, and user menu popover. */

import { loginLocal, logoutSession, setCsrfToken } from "./api.js";
import { getState, setState } from "./state.js";
import { showToast } from "./ui_helpers.js";

export function initAuthUi({ onAuthenticated, onLoggedOut, onOpenAccountTab }) {
  const overlay = document.getElementById("login-overlay");
  const form = document.getElementById("login-form");
  const usernameInput = document.getElementById("login-username");
  const passwordInput = document.getElementById("login-password");
  const errorBox = document.getElementById("login-error");
  const submitBtn = document.getElementById("login-submit-btn");
  const ssoBtn = document.getElementById("sso-bps-btn");
  const ssoHint = document.getElementById("sso-hint");

  const userPillBtn = document.getElementById("user-pill-btn");
  const userPopover = document.getElementById("user-popover");
  const userAvatarChar = document.getElementById("user-avatar-char");
  const userNameLabel = document.getElementById("user-name-label");
  const popoverName = document.getElementById("user-popover-name");
  const popoverMeta = document.getElementById("user-popover-meta");
  const openAccountBtn = document.getElementById("user-open-account-btn");
  const logoutBtn = document.getElementById("user-logout-btn");

  form.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    errorBox.hidden = true;
    submitBtn.disabled = true;
    try {
      const data = await loginLocal(usernameInput.value.trim(), passwordInput.value);
      passwordInput.value = "";
      setState({ user: data.user, authLoaded: true });
      await onAuthenticated();
      showToast(`Selamat datang, ${data.user.display_name || data.user.username}!`, "success");
    } catch (err) {
      errorBox.textContent = err.message || "Gagal masuk.";
      errorBox.hidden = false;
    } finally {
      submitBtn.disabled = false;
    }
  });

  ssoBtn.addEventListener("click", () => {
    const { oidc } = getState();
    if (!oidc.enabled) {
      showToast("SSO BPS OIDC memerlukan OIDC_CLIENT_ID di konfigurasi server (.env).", "info");
      return;
    }
    window.location.assign("/api/auth/oidc/login");
  });

  userPillBtn.addEventListener("click", (ev) => {
    ev.stopPropagation();
    userPopover.hidden = !userPopover.hidden;
  });

  document.addEventListener("click", (ev) => {
    if (!userPopover.hidden && !userPopover.contains(ev.target) && !userPillBtn.contains(ev.target)) {
      userPopover.hidden = true;
    }
  });

  openAccountBtn.addEventListener("click", () => {
    userPopover.hidden = true;
    onOpenAccountTab();
  });

  logoutBtn.addEventListener("click", async () => {
    userPopover.hidden = true;
    try {
      const res = await logoutSession();
      if (res?.csrf_token) {
        setCsrfToken(res.csrf_token);
      }
    } catch (_err) {
      // Proceed with local logout state cleanup
    }
    onLoggedOut();
  });

  function render() {
    const { authLoaded, user, oidc } = getState();
    overlay.hidden = !authLoaded || Boolean(user);

    if (oidc.enabled) {
      ssoBtn.disabled = false;
      ssoHint.textContent = "Anda akan diarahkan ke halaman resmi accounts.bps.go.id (PKCE OIDC).";
    } else {
      ssoBtn.disabled = true;
      ssoHint.textContent =
        "accounts.bps.go.id dilindungi Cloudflare Turnstile; aktifkan OIDC_ENABLED=true & OIDC_CLIENT_ID di .env untuk login browser SSO.";
    }

    if (user) {
      const label = user.display_name || user.username;
      userAvatarChar.textContent = (label[0] || "U").toUpperCase();
      userNameLabel.textContent = user.username;
      popoverName.textContent = label;
      popoverMeta.textContent = `${user.role} · ${user.auth_provider === "oidc" ? "SSO BPS" : "Akun Lokal"}`;
    }
  }

  return { render };
}
