import { register } from "../i18n";

export const t = register("pdf-window", {
  de: {
    dock: "Zurück ins Novapaper-Fenster",
    dockTitle: "PDF zurück neben den Text holen und dieses Fenster schließen",
    download: "PDF herunterladen",
    lonely: "Das zugehörige Novapaper-Fenster ist nicht mehr offen. Dieses Fenster kannst du schließen.",
    windowTitle: "{name} – PDF",
    blocked: "Der Browser hat das PDF-Fenster blockiert. Klicke oben rechts auf das Fenstersymbol oder erlaube Pop-ups für diese Seite.",
    failed: "Das PDF-Fenster konnte nicht geöffnet werden: {error}",
  },
  en: {
    dock: "Back to the Novapaper window",
    dockTitle: "Put the PDF back beside the text and close this window",
    download: "Download PDF",
    lonely: "The Novapaper window this belongs to is no longer open. You can close this window.",
    windowTitle: "{name} – PDF",
    blocked: "The browser blocked the PDF window. Click the window icon at the top right or allow pop-ups for this page.",
    failed: "Could not open the PDF window: {error}",
  },
});
