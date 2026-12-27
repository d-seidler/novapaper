import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { dragToUndock } from "./drag";

let bar: HTMLElement;
let off: () => void;
const onDrop = vi.fn();
const outline = () => document.querySelector<HTMLElement>(".pdf-undock-outline");

function pointer(type: string, x: number, y: number, target: Element = bar) {
  const e = new MouseEvent(type, { bubbles: true, cancelable: true, button: 0, clientX: x, clientY: y, screenX: x + 1000, screenY: y + 50 });
  Object.assign(e, { pointerId: 1, pointerType: "mouse" });
  target.dispatchEvent(e);
}

beforeEach(() => {
  onDrop.mockReset();
  bar = document.createElement("div");
  bar.innerHTML = "<button>+</button><span></span>";
  document.body.append(bar);
  bar.getBoundingClientRect = () => ({ left: 0, right: 400, top: 0, bottom: 38, width: 400, height: 38 }) as DOMRect;
  off = dragToUndock({ bar, pane: bar, onDrop });
});
afterEach(() => {
  off();
  bar.remove();
});

describe("dragging the PDF bar", () => {
  it("undocks where it is dropped", () => {
    pointer("pointerdown", 100, 10);
    pointer("pointermove", 103, 12);
    expect(outline()).toBeNull();
    pointer("pointermove", 300, 200);
    expect(outline()!.hidden).toBe(false);
    pointer("pointerup", 300, 200);
    expect(outline()).toBeNull();
    expect(onDrop).toHaveBeenCalledExactlyOnceWith({ x: 1300, y: 250 });
  });

  it("does nothing when dropped on the bar, cancelled with Esc or started on a button", () => {
    pointer("pointerdown", 100, 10);
    pointer("pointermove", 300, 200);
    pointer("pointermove", 200, 20);
    expect(outline()!.hidden).toBe(true);
    pointer("pointerup", 200, 20);

    pointer("pointerdown", 100, 10);
    pointer("pointermove", 300, 200);
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    expect(outline()).toBeNull();
    pointer("pointerup", 300, 200);

    pointer("pointerdown", 5, 10, bar.querySelector("button")!);
    pointer("pointermove", 300, 200);
    pointer("pointerup", 300, 200);
    expect(onDrop).not.toHaveBeenCalled();
  });
});
