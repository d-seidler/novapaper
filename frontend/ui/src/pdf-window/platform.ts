// Opens the window itself: a popup in the browser, a second app window on the desktop
// (src-tauri/src/pdf_window.rs). Both load pdf.html (page.ts) with the channel id in the hash.

import type { ScreenPoint } from "./drag";

export interface PlatformWindow {
  focus(): void;
  /** Brings the workspace's window to the front (after a jump from the PDF to the text). */
  focusMain(): void;
  close(): void;
}

/**
 * `onClosed` fires once when the window is gone. `at`: the title bar goes under this point (where
 * the PDF was dropped), otherwise the window opens where it was last time. Null: popup blocked.
 */
export type OpenWindow = (
  id: string,
  title: string,
  onClosed: (error?: unknown) => void,
  at?: ScreenPoint,
) => PlatformWindow | null;

const BOUNDS_KEY = "quire.pdf-window";

/** Size and place of the popup from last time, as `window.open` features. */
export function popupFeatures(stored: string | null, screen: { availWidth: number; availHeight: number }, at?: ScreenPoint): string {
  let b: Record<string, unknown> = {};
  try {
    b = JSON.parse(stored ?? "{}") ?? {};
  } catch {
    // unreadable: default size
  }
  const n = (v: unknown) => (typeof v === "number" && Number.isFinite(v) ? Math.round(v) : null);
  const width = Math.max(320, n(b.width) ?? Math.min(900, screen.availWidth));
  const height = Math.max(320, n(b.height) ?? Math.min(1100, screen.availHeight));
  const [left, top] = at ? [Math.round(at.x - width / 2), Math.round(at.y - 14)] : [n(b.left), n(b.top)];
  return `popup,width=${width},height=${height}${left !== null && top !== null ? `,left=${left},top=${top}` : ""}`;
}

/** Called by the popup when it goes away. */
export function rememberPopup(win: Window): void {
  try {
    const { screenX: left, screenY: top, innerWidth: width, innerHeight: height } = win;
    win.localStorage.setItem(BOUNDS_KEY, JSON.stringify({ left, top, width, height }));
  } catch {
    // no storage: default size next time
  }
}

export const inTauri = () => "__TAURI_INTERNALS__" in window;

const openPopup: OpenWindow = (id, _title, onClosed, at) => {
  let stored: string | null = null;
  try {
    stored = localStorage.getItem(BOUNDS_KEY);
  } catch {
    // no storage
  }
  const win = window.open(`/pdf.html#${id}`, `quire-pdf-${id}`, popupFeatures(stored, window.screen, at));
  if (!win) return null;
  // There is no event for "the other window was closed" (a reload looks the same from inside).
  const poll = setInterval(() => {
    if (!win.closed) return;
    clearInterval(poll);
    onClosed();
  }, 250);
  return { focus: () => win.focus(), focusMain: () => window.focus(), close: () => win.close() };
};

const openAppWindow: OpenWindow = (id, title, onClosed, at) => {
  let off: (() => void) | null = null;
  let done = false;
  const closed = (error?: unknown) => {
    if (done) return;
    done = true;
    off?.();
    onClosed(error);
  };
  const core = import("@tauri-apps/api/core");
  const opened = (async () => {
    const { listen } = await import("@tauri-apps/api/event");
    off = await listen<string>("pdf-window-closed", ({ payload }) => {
      if (payload === id) closed();
    });
    await (await core).invoke("pdf_window_open", { id, title, at: at ?? null });
  })();
  opened.catch(closed);
  const act = (action: "focus" | "focus-main" | "close") =>
    void opened
      .then(async () => (await core).invoke("pdf_window_action", { id, action }))
      .catch((err) => console.warn("PDF window:", err));
  return { focus: () => act("focus"), focusMain: () => act("focus-main"), close: () => act("close") };
};

export const openPlatformWindow: OpenWindow = (id, title, onClosed, at) =>
  (inTauri() ? openAppWindow : openPopup)(id, title, onClosed, at);
