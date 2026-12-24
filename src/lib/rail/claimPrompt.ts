// CLAIM-PROMPT-RULES: what the claim prompt enables, what it sends, and what
// the rail does when it hears the send. Pure — no invoke, no DOM — so
// qa/claimPromptAct.test.ts can pin the enable rule and the create-with-no-
// planet path without a webview.

export type ClaimRequest =
  | { kind: "create"; windowId: string; name: string }
  | { kind: "claim"; windowId: string; projectId: string };

/** Claim is live only when it has somewhere to put the window: a selected
    planet, or a typed new-planet name. Neither → disabled. */
export function claimEnable(planetId: string, newName: string): boolean {
  return !!newName.trim() || !!planetId;
}

/** What the Claim click sends. A typed name wins over the menu (the human is
    naming a new planet); otherwise claim onto the selected planet. No window
    and nowhere to go → nothing to send. */
export function claimRequest(
  windowId: string,
  planetId: string,
  newName: string,
): ClaimRequest | null {
  if (!windowId) return null;
  const name = newName.trim();
  if (name) return { kind: "create", windowId, name };
  if (planetId) return { kind: "claim", windowId, projectId: planetId };
  return null;
}

export type ClaimActPayload = {
  kind?: string;
  windowId?: string;
  projectId?: string | null;
  name?: string | null;
};

export type ClaimStep =
  | { act: "create"; windowId: string; name: string }
  | { act: "claim"; windowId: string; projectId: string }
  | null;

/** The rail's half of the same rule. A create with a blank name is a claim
    onto the planet the menu had selected; with no planet either, nothing
    happens (the prompt never sends that, but a stale emit must not mint a
    planet). */
export function railStepFor(payload: ClaimActPayload): ClaimStep {
  const windowId = payload.windowId;
  if (!windowId) return null;
  if (payload.kind === "create") {
    const name = (payload.name ?? "").trim();
    if (name) return { act: "create", windowId, name };
  }
  const projectId = payload.projectId ?? "";
  if (projectId) return { act: "claim", windowId, projectId };
  return null;
}
