import { describe, expect, it } from "vitest";
import { aiUser } from "./ai";
import { AI_USER } from "./types";

describe("aiUser", () => {
  it("keeps Claude's stored identity for every Claude program", () => {
    for (const name of ["claude-code", "claude-ai", "Claude Code"]) expect(aiUser(name)).toBe(AI_USER);
  });

  it.each([
    ["Codex", "ai:codex", "Codex (KI)"],
    ["codex-mcp-client", "ai:codex", "Codex (KI)"],
    ["gemini-cli-mcp-client", "ai:gemini", "Gemini (KI)"],
    ["cursor-vscode", "ai:cursor", "Cursor (KI)"],
    ["Visual Studio Code", "ai:visual-studio-code", "Visual Studio Code (KI)"],
    ["my-agent-mcp-client", "ai:my-agent", "My Agent (KI)"],
    ["Helfer (KI)", "ai:helfer", "Helfer (KI)"],
  ])("%s is %s", (client, id, name) => {
    expect(aiUser(client)).toMatchObject({ id, name, kind: "ai" });
  });

  it("names clients that give no name, and shortens overlong ones", () => {
    for (const name of [undefined, null, "", " ", "quire-bridge", "mcp-client", "…"]) {
      expect(aiUser(name).name).toBe("Assistent (KI)");
    }
    expect(aiUser("X".repeat(500)).name).toBe(`${"X".repeat(40)} (KI)`);
  });
});
