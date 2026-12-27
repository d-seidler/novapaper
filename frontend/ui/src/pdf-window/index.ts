// The detached PDF window, seen from the workspace: opens it, feeds it with every compiled PDF
// and passes on what the user does there. The window's own side is page.ts.

import type { Backend } from "../api/backend";
import type { PdfPoint } from "../api/types";
import { getLocale } from "../i18n";
import type { Anchor } from "../viewer/geometry";
import type { ScreenPoint } from "./drag";
import { openPlatformWindow, type OpenWindow, type PlatformWindow } from "./platform";
import { openChannel, type Channel, type FromWindow, type ToWindow } from "./protocol";

export interface PdfWindowOptions {
  backend: Pick<Backend, "pdf">;
  /** Inverse search in the window. */
  onClick(point: PdfPoint): void;
  onExport(): void;
  onStatus(text: string, kind?: "info" | "error"): void;
  /** The window is gone (closed there, by `close()` or never opened: `error`). */
  onClosed(anchor: Anchor | null, error?: unknown): void;
  /** For tests. */
  openWindow?: OpenWindow;
  openChannel?: (id: string) => Channel;
}

export interface PdfWindowHandle {
  isOpen(): boolean;
  /**
   * Opens the window (call it directly in the click handler: browsers block other popups).
   * False: blocked. `version`: the PDF to show, `anchor`: where to start reading,
   * `at`: where on the screen the PDF was dropped.
   */
  open(title: string, version: number | null, anchor: Anchor | null, at?: ScreenPoint): boolean;
  focus(): void;
  focusMain(): void;
  close(): void;
  /** Loads `backend.pdf()` and shows it as `version`. */
  reload(version: number): Promise<void>;
  showPoints(points: PdfPoint[]): void;
  setTitle(title: string): void;
  relabel(): void;
}

export function createPdfWindow(options: PdfWindowOptions): PdfWindowHandle {
  let win: PlatformWindow | null = null;
  let channel: Channel | null = null;
  let title = "";
  let version: number | null = null;
  let anchor: Anchor | null = null;
  let requests = 0;

  const post = (message: ToWindow) => channel?.postMessage(message);

  async function sendPdf() {
    const request = ++requests;
    const wanted = version;
    if (!channel || wanted === null) return;
    const bytes = await options.backend.pdf();
    // A newer request is on its way, or the window is gone.
    if (request !== requests || !bytes) return;
    post({ type: "pdf", version: wanted, bytes });
  }

  const failed = (err: unknown) => options.onStatus(err instanceof Error ? err.message : String(err), "error");

  function receive(message: FromWindow) {
    if (message.type === "ready") {
      post({ type: "hello", title, locale: getLocale(), anchor });
      void sendPdf().catch(failed);
    } else if (message.type === "click") options.onClick(message.point);
    else if (message.type === "anchor") anchor = message.anchor;
    else if (message.type === "export") options.onExport();
    else if (message.type === "status") options.onStatus(message.text, message.kind);
    else if (message.type === "dock") close();
  }

  function closed(error?: unknown) {
    channel?.close();
    channel = null;
    win = null;
    requests++;
    options.onClosed(anchor, error);
  }

  /** Docked at once: the platform reports the closed window only a moment later. */
  function close() {
    if (!win) return;
    win.close();
    closed();
  }

  return {
    isOpen: () => win !== null,
    open(nextTitle, nextVersion, nextAnchor, at) {
      if (win) {
        win.focus();
        return true;
      }
      title = nextTitle;
      version = nextVersion;
      anchor = nextAnchor;
      const id = Array.from(crypto.getRandomValues(new Uint8Array(12)), (b) => b.toString(16).padStart(2, "0")).join("");
      // Listening before the window loads, so its "ready" is not missed.
      channel = (options.openChannel ?? openChannel)(id);
      channel.onmessage = ({ data }) => receive(data as FromWindow);
      let opened: PlatformWindow | null = null;
      opened = (options.openWindow ?? openPlatformWindow)(id, title, (error) => {
        if (win === opened) closed(error);
      }, at);
      if (!opened) {
        channel.close();
        channel = null;
        return false;
      }
      win = opened;
      return true;
    },
    focus: () => win?.focus(),
    focusMain: () => win?.focusMain(),
    close,
    async reload(next) {
      version = next;
      await sendPdf();
    },
    showPoints: (points) => post({ type: "points", points }),
    setTitle(next) {
      title = next;
      post({ type: "title", title });
    },
    relabel: () => post({ type: "locale", locale: getLocale() }),
  };
}
