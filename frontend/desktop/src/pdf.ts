// Entry of the detached PDF window (pdf.html).
import { startPdfWindow } from "@quire/ui/pdf-window/page";

startPdfWindow(document.querySelector<HTMLElement>("#pdf")!);
