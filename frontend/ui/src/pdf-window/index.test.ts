import { describe, expect, it, vi } from "vitest";
import { checkBundles } from "../i18n";
import { createPdfWindow, type PdfWindowOptions } from "./index";
import { popupFeatures, type PlatformWindow } from "./platform";
import type { Channel, FromWindow, ToWindow } from "./protocol";

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));
const bytes = (n: number) => new Uint8Array([n]).buffer;

function setup(over: Partial<PdfWindowOptions> = {}) {
  const sent: ToWindow[] = [];
  const channel: Channel = { postMessage: (m) => void sent.push(m as ToWindow), onmessage: null, close: vi.fn() };
  const platform = { focus: vi.fn(), focusMain: vi.fn(), close: vi.fn() } satisfies PlatformWindow;
  let gone: (error?: unknown) => void = () => {};
  const events = { onClick: vi.fn(), onExport: vi.fn(), onStatus: vi.fn(), onClosed: vi.fn() };
  const handle = createPdfWindow({
    backend: { pdf: async () => bytes(1) },
    ...events,
    openChannel: () => channel,
    openWindow: (_id, _title, onClosed) => {
      gone = onClosed;
      return platform;
    },
    ...over,
  });
  const receive = (m: FromWindow) => channel.onmessage?.({ data: m } as MessageEvent);
  return { handle, sent, channel, platform, events, receive, gone: (e?: unknown) => gone(e) };
}

describe("detached PDF window", () => {
  it("sends title, position and PDF once the window has loaded, and again after its reload", async () => {
    const { handle, sent, receive } = setup();
    expect(handle.open("Bericht – PDF", 7, { page: 3, offset: 0.5 })).toBe(true);
    expect(sent).toEqual([]);
    receive({ type: "ready" });
    await flush();
    expect(sent.map((m) => m.type)).toEqual(["hello", "pdf"]);
    expect(sent[0]).toMatchObject({ title: "Bericht – PDF", anchor: { page: 3, offset: 0.5 } });
    expect(sent[1]).toMatchObject({ version: 7 });
    receive({ type: "anchor", anchor: { page: 5, offset: 0 } });
    receive({ type: "ready" });
    await flush();
    expect(sent[2]).toMatchObject({ type: "hello", anchor: { page: 5, offset: 0 } });
    expect(sent[3]).toMatchObject({ type: "pdf", version: 7 });
  });

  it("sends only the newest PDF when compilations overlap", async () => {
    const waiting: ((b: ArrayBuffer) => void)[] = [];
    const { handle, sent } = setup({ backend: { pdf: () => new Promise((resolve) => waiting.push(resolve)) } });
    handle.open("x", null, null);
    void handle.reload(1);
    void handle.reload(2);
    waiting[1](bytes(2));
    waiting[0](bytes(1));
    await flush();
    expect(sent).toEqual([{ type: "pdf", version: 2, bytes: bytes(2) }]);
  });

  it("passes clicks, export and errors on, and docks on request", () => {
    const { handle, events, platform, receive } = setup();
    handle.open("x", null, null);
    const point = { page: 0, x: 1, y: 2 };
    receive({ type: "click", point });
    receive({ type: "export" });
    receive({ type: "status", text: "kaputt", kind: "error" });
    receive({ type: "dock" });
    expect(events.onClick).toHaveBeenCalledWith(point);
    expect(events.onExport).toHaveBeenCalledOnce();
    expect(events.onStatus).toHaveBeenCalledWith("kaputt", "error");
    expect(platform.close).toHaveBeenCalledOnce();
  });

  it("reports the last reading position when the window is gone", () => {
    const { handle, events, channel, receive, gone } = setup();
    handle.open("x", 1, null);
    receive({ type: "anchor", anchor: { page: 2, offset: 0.25 } });
    gone();
    expect(handle.isOpen()).toBe(false);
    expect(channel.close).toHaveBeenCalledOnce();
    expect(events.onClosed).toHaveBeenCalledWith({ page: 2, offset: 0.25 }, undefined);
  });

  it("can open again right after closing", () => {
    const opened: ((error?: unknown) => void)[] = [];
    const { handle, events } = setup({
      openWindow: (_id, _title, onClosed) => (opened.push(onClosed), { focus() {}, focusMain() {}, close() {} }),
    });
    handle.open("x", 1, null);
    handle.close();
    expect(handle.isOpen()).toBe(false);
    expect(events.onClosed).toHaveBeenCalledOnce();
    handle.open("x", 1, null);
    // The late report of the first window does not touch the second.
    opened[0]();
    expect(opened.length).toBe(2);
    expect(handle.isOpen()).toBe(true);
    expect(events.onClosed).toHaveBeenCalledOnce();
  });

  it("opens only one window and reports a blocked popup", () => {
    const { handle, platform } = setup();
    handle.open("x", 1, null);
    expect(handle.open("x", 1, null)).toBe(true);
    expect(platform.focus).toHaveBeenCalledOnce();

    const blocked = setup({ openWindow: () => null });
    expect(blocked.handle.open("x", 1, null)).toBe(false);
    expect(blocked.handle.isOpen()).toBe(false);
    expect(blocked.channel.close).toHaveBeenCalledOnce();
  });

  it("opens the popup where it was last time", () => {
    const screen = { availWidth: 1400, availHeight: 800 };
    expect(popupFeatures(null, screen)).toBe("popup,width=900,height=800");
    expect(popupFeatures("{broken", screen)).toBe("popup,width=900,height=800");
    expect(popupFeatures('{"left":-1200,"top":40,"width":700,"height":1000}', screen)).toBe(
      "popup,width=700,height=1000,left=-1200,top=40",
    );
    // Dropped somewhere: the title bar goes under the pointer.
    expect(popupFeatures('{"left":-1200,"top":40,"width":700,"height":1000}', screen, { x: 900, y: 300 })).toBe(
      "popup,width=700,height=1000,left=550,top=286",
    );
  });

  it("has its texts in both languages", () => expect(checkBundles()).toEqual([]));
});
