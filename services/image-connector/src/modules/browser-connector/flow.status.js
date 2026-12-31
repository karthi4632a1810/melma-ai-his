/**
 * Checks Google Flow authentication status strictly via visible URL & non-sensitive UI cues.
 * NEVER reads cookies, tokens, localStorage secrets, or password fields.
 */
export async function detectFlowAuthStatus(page, previousStatus = "disconnected") {
  if (!page || page.isClosed()) {
    return {
      status: "disconnected",
      current_origin: null,
      message: "Browser session is closed.",
    };
  }

  const rawUrl = page.url() || "";
  let origin = null;
  let host = "";
  try {
    const u = new URL(rawUrl);
    origin = u.origin;
    host = u.hostname.toLowerCase();
  } catch {
    return {
      status: "starting",
      current_origin: null,
      message: "Initializing Google Flow page...",
    };
  }

  // Redirected to Google sign-in / account selection -> user must authenticate manually.
  if (host === "accounts.google.com" || host === "myaccount.google.com") {
    const expired = previousStatus === "connected";
    return {
      status: expired ? "session_expired" : "auth_required",
      current_origin: origin,
      message: expired
        ? "Google session expired. Please sign in again inside the visible Flow browser window."
        : "Sign in manually to your Google account inside the visible Flow browser window.",
    };
  }

  // On Flow / Labs host: inspect only visible Sign-In button presence (never touch cookies/inputs).
  if (host.includes("labs.google") || host.includes("flow.google") || host.includes("aitestkitchen")) {
    const needsSignIn = await page
      .evaluate(() => {
        const btns = Array.from(document.querySelectorAll("a, button"));
        return btns.some((el) => {
          const txt = (el.textContent || "").trim().toLowerCase();
          return txt === "sign in" || txt === "sign in with google" || txt === "log in";
        });
      })
      .catch(() => false);

    if (needsSignIn) {
      const expired = previousStatus === "connected";
      return {
        status: expired ? "session_expired" : "auth_required",
        current_origin: origin,
        message: "Click Sign in inside the Google Flow window to authenticate manually.",
      };
    }

    return {
      status: "connected",
      current_origin: origin,
      message: "Google Flow is open and ready for user-operated generation.",
    };
  }

  return {
    status: "starting",
    current_origin: origin,
    message: `Browser currently at ${origin}.`,
  };
}
