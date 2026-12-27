// Messages between the workspace and its detached PDF window. Both are pages of the same origin
// (web: a popup, desktop: a second app window), so a BroadcastChannel connects them. Its name
// contains a random id: other tabs and windows do not take part.

import type { PdfPoint } from "../api/types";
import type { Locale } from "../i18n";
import type { Anchor } from "../viewer/geometry";

export type ToWindow =
  | { type: "hello"; title: string; locale: Locale; anchor: Anchor | null }
  | { type: "title"; title: string }
  | { type: "locale"; locale: Locale }
  | { type: "pdf"; version: number; bytes: ArrayBuffer }
  | { type: "points"; points: PdfPoint[] };

export type FromWindow =
  /** Loaded (again): the workspace answers with "hello" and the current PDF. */
  | { type: "ready" }
  /** Inverse search. */
  | { type: "click"; point: PdfPoint }
  /** Reading position, to go on there after docking. */
  | { type: "anchor"; anchor: Anchor }
  | { type: "export" }
  | { type: "dock" }
  | { type: "status"; text: string; kind?: "info" | "error" };

/** The part of BroadcastChannel both sides use. */
export interface Channel {
  postMessage(message: unknown): void;
  onmessage: ((event: MessageEvent) => void) | null;
  close(): void;
}

export const openChannel = (id: string): Channel => new BroadcastChannel(`quire-pdf-${id}`);
