// The detached PDF window itself (pdf.html of the web and the desktop app): the normal viewer,
// fed by the workspace over the channel named in the URL hash.

import "../styles.css";
import "./page.css";
import type { BusEvents } from "../bus";
import { Bus } from "../bus";
import { getLocale, setLocale } from "../i18n";
import { iconLabel } from "../icons";
import { createViewer } from "../viewer";
import { t } from "./i18n";
import { inTauri, rememberPopup } from "./platform";
import { openChannel, type FromWindow, type ToWindow } from "./protocol";

/** Without an answer after this time the workspace is gone (window restored by the browser). */
const LONELY_MS = 4000;

function iconButton(name: "download" | "dock", run: () => void) {
  const button = document.createElement("button");
  button.type = "button";
  const label = iconLabel(button, name, { iconOnly: true });
  button.addEventListener("click", run);
  return { button, label };
}

export function startPdfWindow(root: HTMLElement, id = location.hash.slice(1)): void {
  const channel = openChannel(id);
  const send = (message: FromWindow) => channel.postMessage(message);
  const bus = new Bus();
  let bytes: ArrayBuffer | null = null;

  root.classList.add("pdf-window", "qs-pdf");
  const bar = document.createElement("div");
  bar.className = "pdf-bar";
  const host = document.createElement("section");
  host.id = "viewer";
  const lonely = document.createElement("p");
  lonely.className = "pdf-window-lonely";
  lonely.hidden = true;
  lonely.setAttribute("role", "status");
  root.replaceChildren(bar, lonely, host);

  // PDF.js takes the buffer it is given: hand out a copy.
  const viewer = createViewer(host, { pdf: async () => bytes?.slice(0) ?? null }, bus);
  const dock = iconButton("dock", () => send({ type: "dock" }));
  const download = iconButton("download", () => send({ type: "export" }));
  bar.append(dock.button, download.button, viewer.toolbar);

  function relabel() {
    document.documentElement.lang = getLocale();
    dock.label.textContent = t("dock");
    dock.button.title = t("dockTitle");
    download.label.textContent = t("download");
    download.button.title = `${t("download")} (⌘E)`;
    lonely.textContent = t("lonely");
    viewer.relabel();
  }
  relabel();

  function setTitle(title: string) {
    document.title = title;
    if (!inTauri()) return;
    void import("@tauri-apps/api/window")
      .then(({ getCurrentWindow }) => getCurrentWindow().setTitle(title))
      .catch((err) => console.warn("title:", err));
  }

  const lonelyTimer = setTimeout(() => (lonely.hidden = false), LONELY_MS);
  let start: ToWindow & { type: "hello" } | null = null;
  let shown = false;
  channel.onmessage = async ({ data }: MessageEvent) => {
    const message = data as ToWindow;
    if (message.type === "hello") {
      clearTimeout(lonelyTimer);
      lonely.hidden = true;
      if (!shown) start = message;
      setTitle(message.title);
      setLocale(message.locale);
      relabel();
    } else if (message.type === "title") setTitle(message.title);
    else if (message.type === "locale") {
      setLocale(message.locale);
      relabel();
    } else if (message.type === "points") viewer.showPoints(message.points);
    else if (message.type === "pdf") {
      bytes = message.bytes;
      await viewer.reload(message.version);
      if (shown || !viewer.anchor()) return;
      shown = true;
      if (start?.anchor) viewer.setAnchor(start.anchor);
    }
  };

  bus.on("pdf-click", ({ point }: BusEvents["pdf-click"]) => {
    send({ type: "click", point });
    // Only this window has the click, so only it may bring the editor to the front (web).
    if (!inTauri()) (window.opener as Window | null)?.focus();
  });
  bus.on("status", ({ text, kind }) => send({ type: "status", text, kind }));

  let anchorTimer: ReturnType<typeof setTimeout> | undefined;
  host.addEventListener(
    "scroll",
    () => {
      clearTimeout(anchorTimer);
      anchorTimer = setTimeout(() => {
        const anchor = shown && viewer.anchor();
        if (anchor) send({ type: "anchor", anchor });
      }, 100);
    },
    true,
  );

  window.addEventListener("keydown", (e) => {
    const mod = (e.metaKey || e.ctrlKey) && !e.shiftKey && !e.altKey;
    if (!mod) return;
    const key = e.key.toLowerCase();
    if (key === "e") send({ type: "export" });
    // Everything is saved and compiled in the workspace; keep the browser's "save page" away.
    else if (key !== "s") return;
    e.preventDefault();
  });
  if (!inTauri()) window.addEventListener("pagehide", () => rememberPopup(window));

  send({ type: "ready" });
}
