## Application architecture
- Do not put secret values in the repo.
- Avoid rewriting published git history — force pushing, or rebasing/amending/squashing commits that are already pushed.
- Keep TanStack Start routing and SSR for the web UI, with one leaf route per operational module, because the web UI depends on this bootstrap.
- Keep domain contracts and state machines independent of UI; validate persisted input with Zod because local files and integration messages are untrusted.
- Persist web registries in hydrated browser storage and desktop registries through fixed-key Rust JSON IPC with acknowledged writes; reserve SQLite for a future backend because desktop Phase 02 needs no database.
- Build Tauri from a separate static Vite entry reusing the TanStack route tree, while keeping Start SSR for the web; dynamically load Tauri IPC only after environment detection because browsers have no native services.
- Scope native commands to the main local window and fixed application-owned files, without shell/process or generic filesystem permissions, because diagnostics must not grant arbitrary computer access.
- Restrict runtime commands to a centralized agent state machine and emergency lock; unavailable simulator services must never enable execution.
- Serialize registry mutations against the latest acknowledged state and share native storage bounds with the web; concurrent writes must not lose records or silently discard errors during shutdown.
