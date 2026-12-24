# companion

The mouth and the companion backend.

Start at `companion.rs` (`mod.rs` is `#[path = "companion.rs"]`). `one_wire` is the OpenAI-compatible HTTP mouth (Ollama, LM Studio, OpenRouter, custom base URL) with native SSE and tool calling. `companion_tools` is the tiered tool registry on that wire.

`talk_mac.m` is compiled from `build.rs`. The page is `src/lib/CompanionPage.svelte`.
