/** Alpha model-setup copy. No Svelte. node:test imports this file. */

export const LMSTUDIO_OFF =
  "LM Studio is installed, but its server is off. In LM Studio choose Developer > Start Server, port 1234, then Look again.";

export const HARNESS_GROUP = "Agent harnesses";

export const HARNESS_BLURB =
  "Companion attaches one brain (local server, OpenRouter/OpenAI-compatible API, or a chat-capable agent seat). Planets pin a permanent agent seat for expanded planet chat.";

export const HARNESSES: { id: string; line: string; companion: boolean }[] = [
  { id: "grok", line: "Grok CLI. Companion + Planets.", companion: true },
  { id: "goose", line: "Goose CLI on this Mac. Companion + Planets.", companion: true },
  { id: "cursor", line: "Cursor agent. Planets.", companion: false },
  { id: "hermes", line: "Hermes chat app seat. Companion + Planets.", companion: true },
  { id: "pi", line: "Pi coding agent in Terminal. Planets.", companion: false },
];

export function harnessLine(id: string): string {
  return HARNESSES.find((h) => h.id === id)?.line ?? "Agent harness for Companion or Planets.";
}

export function isOpenRouterHost(base: string): boolean {
  try {
    const host = new URL(base).hostname.toLowerCase();
    return host === "openrouter.ai" || host.endsWith(".openrouter.ai");
  } catch {
    return false;
  }
}
