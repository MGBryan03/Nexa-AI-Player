<!-- LOVABLE:BEGIN -->
> [!IMPORTANT]
> This project is connected to [Lovable](https://lovable.dev). Avoid rewriting
> published git history — force pushing, or rebasing/amending/squashing commits
> that are already pushed — as it rewrites history on Lovable's side and the
> user will likely lose their project history.
>
> Commits you push to the connected branch sync back to Lovable and show up in
> the editor, so keep the branch in a working state.

## What Lovable manages

Rules outside this block are the project's own. Change the pieces below in
Lovable, not by hand. With the [Lovable MCP](https://mcp.lovable.dev)
connected, `send_message` asks Lovable to do it; otherwise ask the user to
use the editor.

- **Database.** Do not add or edit `supabase/migrations/` or `drizzle/`.
  Ask Lovable to change the schema.
- **Generated files.** Do not edit a file whose header says it is automatically
  generated.
- **AI gateway.** Keep model calls on Lovable's gateway, and keep
  `LOVABLE_API_KEY` out of browser code.
- **Connectors.** Lovable provides native connectors. `list_connectors` shows
  which are enabled; `add_connector` only returns the dashboard link. When a
  connector is enabled, calls go through the connector gateway and need
  `LOVABLE_API_KEY`. When Lovable does not provide one, users can bring their
  own key and store it in Secrets.
- **Secrets.** Lovable manages them. Do not put secret values in the repo.
<!-- LOVABLE:END -->

## Application architecture
- Keep TanStack Start routing and SSR for the web UI, with one leaf route per operational module, because the Lovable preview depends on this bootstrap.
- Keep domain contracts and state machines independent of UI; validate persisted input with Zod because local files and integration messages are untrusted.
- Persist web registries in hydrated browser storage and desktop registries through fixed-key Rust JSON IPC with acknowledged writes; reserve SQLite for a future backend because desktop Phase 02 needs no database.
- Build Tauri from a separate static Vite entry reusing the TanStack route tree, while keeping Start SSR for the web; dynamically load Tauri IPC only after environment detection because browsers have no native services.
- Scope native commands to the main local window and fixed application-owned files, without shell/process or generic filesystem permissions, because diagnostics must not grant arbitrary computer access.
- Restrict runtime commands to a centralized agent state machine and emergency lock; unavailable simulator services must never enable execution.
- Serialize registry mutations against the latest acknowledged state and share native storage bounds with the web; concurrent writes must not lose records or silently discard errors during shutdown.
