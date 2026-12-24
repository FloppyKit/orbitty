<script lang="ts">
  // GO-ORBITTY-AGENT-CHAT (23) AC2: the seat disc — 1-2 initials on a hue
  // from the seat's stable seed. No drawing, no asset; the dark disc keeps
  // the dark theme (no light elements).
// @ts-expect-error Node's test runner needs the .ts suffix; the bundler flag for it is off.
  import { glyphFor, seedFor } from "./agentChat.ts";

  let { seat, label }: { seat: string; label: string } = $props();

  const glyph = $derived(glyphFor(label, seedFor(seat)));
</script>

<!-- The hue rides a custom prop so the disc stays one rule in dock.css. -->
<div class="seatglyph" style="--gh: {glyph.hue}" aria-hidden="true">
  <span>{glyph.text}</span>
</div>
