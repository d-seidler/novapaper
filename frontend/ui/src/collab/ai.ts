// Which author an AI client's changes get. The client names itself in the MCP handshake
// (`clientInfo`), e.g. "claude-code", "Codex" or "gemini-cli-mcp-client".

import { storedAiSuffix } from "./i18n";
import { AI_USER, type CollabUser } from "./types";

/** Programs of one AI share its name, whichever variant connects. */
const KNOWN: [RegExp, string][] = [
  [/codex/i, "Codex"],
  [/gemini/i, "Gemini"],
  [/antigravity/i, "Antigravity"],
  [/cursor/i, "Cursor"],
];

const MAX_NAME = 40;

/** Author of the changes of the MCP client `client`; clients without a name are "Assistent (KI)". */
export function aiUser(client?: string | null): CollabUser {
  const given = (client ?? "").replace(/[\p{C}\s]+/gu, " ").trim();
  if (/claude/i.test(given)) return AI_USER;
  const name = KNOWN.find(([pattern]) => pattern.test(given))?.[1] ?? readable(given);
  const slug = name.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, "-").replace(/^-|-$/g, "");
  if (!slug || /^(novapaper|quire)/.test(slug)) return { ...AI_USER, id: "ai:assistent", name: `Assistent${storedAiSuffix}` };
  return { ...AI_USER, id: `ai:${slug}`, name: name + storedAiSuffix };
}

/** "my-agent-mcp-client" → "My Agent"; names already written for people stay as they are. */
function readable(given: string): string {
  const name = given
    .replace(/\s*\((KI|AI)\)$/i, "")
    .replace(/((^|[-_ ])(mcp|client))+$/i, "");
  const words = /[\p{Lu} ]/u.test(name)
    ? name
    : name.split(/[-_]+/).filter(Boolean).map((w) => w[0].toUpperCase() + w.slice(1)).join(" ");
  return [...words].slice(0, MAX_NAME).join("").trim();
}
