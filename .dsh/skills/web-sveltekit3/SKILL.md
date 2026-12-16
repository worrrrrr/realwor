---
name: web-sveltekit3
description: "Use when working on apps/web in this repo: the SvelteKit 3 + Svelte 5 runes + Tailwind 4 + Bun web app for Realwor (chat, agents, prompts/tools, themes). Covers version-specific imports, remote functions, theme tokens, and verification."
whenToUse: "Editing or debugging apps/web routes, components, remote functions, database-backed settings, themes, or the agent chat UI."
---

# apps/web — SvelteKit 3 app conventions

The workspace contains two unrelated stacks:

- `crates/*` + `apps/desktop` = the earlier Rust desktop agent experiment.
- `apps/web` = the active SvelteKit web app. The user chose SvelteKit here and does
  not want Tauri/Rust for this app at the moment.

## Verified toolchain (2026-12-16)

`package.json` ranges can differ from the installed resolution. Before relying on
an API, check installed packages (for example `node -e "console.log(require('./node_modules/@sveltejs/kit/package.json').version)"`):

- `@sveltejs/kit` 3.5.3 (package range ^3.2.0)
- `svelte` 5.61.0 (runes + experimental async)
- `vite` 8.4.3, `@sveltejs/vite-plugin-svelte` 7.3.3
- `tailwindcss` 4.3.5, `@tailwindcss/vite` 4.3.5
- `typescript` 6.0.3, `svelte-check` 4.8.0
- `ai` 7.1.5, `@ai-sdk/svelte` 5.0.195, `ai-sdk-ollama` 4.7.0, `zod` 4.6.7
- provider SDKs installed: `@ai-sdk/openai` 4.0.136,
  `@ai-sdk/anthropic` 4.0.121, `@ai-sdk/google` 4.0.141,
  `@ai-sdk/openai-compatible` 3.0.106
- runner: Bun (`bun run check`, `bun run dev`, `bun run build`)

Official references:
- SvelteKit 3 migration: https://svelte.dev/docs/kit/migrating-to-sveltekit-3
- Remote functions: https://svelte.dev/docs/kit/remote-functions
- `#lib`: https://svelte.dev/docs/kit/$lib

## SvelteKit 3 specifics (important)

- **No `svelte.config.js`**. Configuration lives in `apps/web/vite.config.ts` via
  `sveltekit({...})`; this project enables:
  - `compilerOptions.experimental.async: true`
  - `experimental.remoteFunctions: true`
- **`$lib` is gone; use `#lib`**, declared in `package.json`:
  ```json
  "imports": { "#lib": "./src/lib/index.js", "#lib/*": "./src/lib/*" }
  ```
  Imports must carry a module extension. Existing code uses `.ts` for TS modules,
  `.svelte` for components, and `.remote.ts` for remote modules:
  ```ts
  import { getChats } from '#lib/remote/chats.remote.ts';
  import Button from '#lib/components/ui/Button.svelte';
  import { db } from '#lib/server/database.ts';
  ```
  Do **not** switch to `$lib`, and do not add a `paths`/`baseUrl` workaround to
  `tsconfig.json`. The earlier check failure was missing extensions, not a missing
  alias.
- `tsconfig.json` extends `$app/tsconfig`; keep `strict: true`.
- `$app/stores` is removed: use `page` from `$app/state`. `invalidateAll` is
  deprecated in favour of `refreshAll`; `goto` options changed
  (`invalidateAll` → `refreshAll`, `keepFocus`/`noScroll` → `reset`).
- Remote modules (`*.remote.ts`): use `query`, `command`, `form` from `$app/server`
  and validate arguments with Zod. Put them outside `src/lib/server` if client code
  imports them; server-only DB code is in `src/lib/server/`.
  Calling a query from a component uses `await` in `$derived(await ...)` and
  async rendering; mutations use `command(...)`.
- Svelte 5 runes: `$state`, `$derived`, `$derived.by`, `$effect`, `$props`,
  `$bindable`, and snippets. Do not use Svelte 4 `export let`, `$:`, or writable
  stores for new component state.
- Tailwind v4: `@import "tailwindcss"` plus `@theme` tokens. Component classes in
  this repo use `bg-bg`, `bg-surface`, `bg-surface-2`, `text-fg`, `text-muted`,
  `border-border`, `text-accent`, `bg-accent`, `text-accent-fg`. Define matching
  `--color-*` tokens in `src/routes/layout.css` from `--theme-*` and make
  `applyThemeToDom()` set those variables. Do not use the older `--bg-app` /
  `--bg-panel` names in new components.
- Root layout should apply the saved theme and render `<Toaster />`; the
  `getSettings()` remote query returns `{ ollamaBaseUrl, defaultModel, theme }`.

## Backend already present

- `src/lib/server/database.ts`: Bun SQLite (`data/app.sqlite`) with tables
  `settings`, `agents`, `skills`, `agent_skills`, `projects`, `chats`, `messages`
  and seeded default agent/builtin skills. Seed only runs when tables are empty.
- `src/lib/server/agent.ts`: `ToolLoopAgent` + `ai-sdk-ollama`; prompt skills
  (`kind === 'prompt'`) add extra instructions; webhook/builtin skills become
  tools.
- `src/lib/server/tools.ts`: builtin tools `calculate`, `getCurrentTime`,
  `readProjectContext`, `appendProjectNote`; webhook tools from `skills.config`.
- `src/routes/api/chat/+server.ts`: streams via `createAgentUIStreamResponse`.
- `src/lib/remote/*`: typed query/command functions for chats, agents, skills,
  projects, settings.

## Multi-provider layer

- SQLite table `providers (id, name, kind, base_url, api_key, requires_api_key,
  enabled, created_at, updated_at)`, plus `agents.provider_id` (migrated with
  `PRAGMA table_info` + `ALTER TABLE`) and settings `default_provider_id`,
  `default_model`. Existing DBs seed one `provider-ollama` row from the old
  `ollama_base_url`.
- Kinds: `ollama`, `openai`, `anthropic`, `google`, `openai-compatible`.
  `src/lib/providers.ts` holds templates (OpenAI, Anthropic, Google, DeepSeek,
  OpenRouter, Groq, Ollama, custom), labels, tone classes and public types.
- `src/lib/server/providers.ts`: model discovery per kind (Ollama `/api/tags`;
  OpenAI-compatible `/models`; Anthropic `/models` with `x-api-key` +
  `anthropic-version`; Google `/models?key=`), model creation via
  `createOpenAI/createAnthropic/createGoogle/createOpenAICompatible/createOllama`,
  and summary conversion. `src/lib/server/agent.ts` resolves the provider from
  agent/provider override/default and builds the model from it.
- `src/lib/remote/providers.remote.ts`: `getProviders`, `getProviderModels`,
  `testProvider`, `saveProvider`, `setDefaultProvider`, `deleteProvider`.
  Raw API keys never go to the client: `getProviders` exposes `hasApiKey` and a
  last-four hint; editing with an empty key keeps the stored one. Deleting the
  last provider is rejected; deleting a provider nulls referencing agents and
  repoints the default.
- UI: Settings tabs are General / Providers / Agent / Prompts / Tools.
  `ProviderSettingsPanel.svelte` has provider cards, add/edit dialog with
  template chooser, test connection + model preview, enable switch, default
  action and delete. Agent tab/page select provider + model; chat page loads the
  agent's provider models and falls back to the first available model when the
  agent's model is unavailable.
- `getProviderModels` takes a required string argument (pass `''` for the
  default provider); its result includes `providerId` so async UI effects can
  reject stale results when switching providers.

## Shell, rails and sidebars

- App shell is `Rails.svelte` (56px icon rail) + `SidebarLeft.svelte` (256px
  contextual list) + main + `SidebarRight.svelte` (240px contextual inspector,
  only shown at `xl`) + `<Toaster />`, all inside the root layout.
- `SidebarLeft` switches content by pathname: `/chat` and `/` show chat history,
  `/agent` agents, `/project` projects, `/skill` skills, `/settings` settings
  tabs. It fetches `getChats/getAgents/getProjects/getSkills`; keep rows compact.
- `SidebarRight` switches by route and inspects the current chat/agent/project/
  skill: agent + provider + assigned skills, project default agent, skill config,
  or workspace counts/recent chats on home/settings.
- Rail icons are customizable from the bottom `...` popover; visibility is
  persisted in localStorage key `realwor.rails.visible`. The bottom cluster is
  `...` → Theme palette popover → Settings.
- `ThemeMenu.svelte` is the compact palette popover; it uses `THEME_PRESETS`,
  `applyThemeToDom`, and `updateTheme`, and closes after choosing.
- Gotcha: `Popover`'s trigger snippet receives `{ toggle, open }`; the trigger
  button must call `onclick={() => toggle()}` or the popover never opens.

## UI target

User asked for a SvelteKit app with:

1. a **chat channel** (sidebar history + new chat + `/chat/[id]` streaming chat);
2. **settings for Agent, Prompts and Tools** (currently `settings/+page.svelte`
   only has Ollama/model/theme; agents and skills have separate old pages).

Do not redirect `/` away: `src/routes/+page.svelte` is the real home/dashboard
(recent chats + links to Agent/Prompts/Tools settings). The shell is
`Rails.svelte` (icon rail) + `SidebarLeft.svelte` (chat history) + main content;
the root layout applies the saved theme and renders `<Toaster />`.

Keep Thai UI copy where the existing app uses Thai. Use existing UI primitives
(`Button`, `Input`, `Textarea`, `Dialog`, `Combobox`, `Switch`, `Tabs`, `Badge`)
and lucide icons already used in the repo.

## Component layer (built for app composition)

Prefer these reusable components before writing new page-level markup:

- `#lib/components/ui/Box.svelte` — surface/padding/radius/border primitive
- `#lib/components/ui/Card.svelte` — Box + title/description/actions/footer
- `#lib/components/ui/List.svelte` — generic `items` + `item` snippet + empty
  snippet + key function; used by Prompt/Tool settings lists
- `#lib/components/ai/Chat.svelte` — controlled chat pane
  (`messages`, `streaming`, agents/models comboboxes, composer, regenerate;
  caller owns the AI SDK `Chat` client)
- `#lib/components/ai/CodeBlock.svelte` — code panel with language/title and
  copy button; used by ChatMessage (triple-backtick fences) and Trace
- `#lib/components/ai/Trace.svelte` — collapsible trace steps with tool/
  reasoning/status kinds, status icon and input/output/error CodeBlocks;
  `ToolCallCard` maps an AI SDK tool part to a `TraceStep`
- shared data types live in `src/lib/types.ts` (`AgentWithSkills`, `TraceStep`,
  `TraceKind`, `TraceStatus`); fenced-code splitting is in
  `src/lib/components/ai/codeFence.ts`

## Verify before claiming done

```powershell
cd apps/web
bun run check
bun run build
```

`bun run check` should be 0 errors, 0 warnings. Also check the dev/build output
for runtime errors. Record exact command results in the final report.
