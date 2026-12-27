// Pulling the bar above the PDF away undocks the PDF: an outline follows the pointer, and
// dropping it opens the window there. Dropping on the bar itself or Esc does nothing.

export interface ScreenPoint {
  x: number;
  y: number;
}

/** Pointer travel (px) before a press on the bar counts as dragging. */
const START = 8;

export interface DragOptions {
  bar: HTMLElement;
  /** What the outline is as large as (the PDF column). */
  pane: HTMLElement;
  /** Released away from the bar; `at` is the pointer in screen coordinates. */
  onDrop(at: ScreenPoint): void;
}

/** Returns the clean-up function. */
export function dragToUndock({ bar, pane, onDrop }: DragOptions): () => void {
  let from: { x: number; y: number; id: number } | null = null;
  let outline: HTMLElement | null = null;

  const overBar = (e: PointerEvent) => {
    const r = bar.getBoundingClientRect();
    return e.clientX >= r.left && e.clientX <= r.right && e.clientY >= r.top && e.clientY <= r.bottom;
  };

  function stop() {
    if (from && bar.hasPointerCapture?.(from.id)) bar.releasePointerCapture(from.id);
    from = null;
    outline?.remove();
    outline = null;
    bar.classList.remove("dragging");
  }

  function down(e: PointerEvent) {
    if (e.button !== 0 || e.pointerType === "touch") return;
    if ((e.target as Element).closest("button, input, a")) return;
    // No text selection while dragging.
    e.preventDefault();
    from = { x: e.clientX, y: e.clientY, id: e.pointerId };
    // Moves outside the window (another screen) arrive here as well.
    bar.setPointerCapture?.(e.pointerId);
  }

  function move(e: PointerEvent) {
    if (!from || e.pointerId !== from.id) return;
    if (!outline) {
      if (Math.hypot(e.clientX - from.x, e.clientY - from.y) < START) return;
      const r = pane.getBoundingClientRect();
      outline = document.createElement("div");
      outline.className = "pdf-undock-outline";
      outline.style.width = `${r.width}px`;
      outline.style.height = `${r.height}px`;
      // The outline is held where the bar was grabbed.
      outline.dataset.dx = String(from.x - r.left);
      outline.dataset.dy = String(from.y - r.top);
      document.body.append(outline);
      bar.classList.add("dragging");
    }
    outline.hidden = overBar(e);
    outline.style.transform = `translate(${e.clientX - Number(outline.dataset.dx)}px, ${e.clientY - Number(outline.dataset.dy)}px)`;
  }

  function up(e: PointerEvent) {
    if (!from || e.pointerId !== from.id) return;
    const drop = outline !== null && !overBar(e);
    stop();
    if (drop) onDrop({ x: e.screenX, y: e.screenY });
  }

  function key(e: KeyboardEvent) {
    if (e.key !== "Escape" || !from) return;
    e.preventDefault();
    e.stopPropagation();
    stop();
  }

  bar.classList.add("undockable");
  bar.addEventListener("pointerdown", down);
  bar.addEventListener("pointermove", move);
  bar.addEventListener("pointerup", up);
  bar.addEventListener("pointercancel", stop);
  window.addEventListener("keydown", key, true);
  return () => {
    stop();
    bar.classList.remove("undockable");
    bar.removeEventListener("pointerdown", down);
    bar.removeEventListener("pointermove", move);
    bar.removeEventListener("pointerup", up);
    bar.removeEventListener("pointercancel", stop);
    window.removeEventListener("keydown", key, true);
  };
}
