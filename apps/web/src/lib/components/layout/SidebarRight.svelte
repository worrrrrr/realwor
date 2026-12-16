<script lang="ts">
    import { page } from '$app/state';
    import {
        Bot,
        FolderKanban,
        Info,
        MessagesCircle,
        Sparkles,
        Wrench
    } from '@lucide/svelte';
    import Badge from '#lib/components/ui/Badge.svelte';
    import { providerKindLabel } from '#lib/providers.ts';
    import { getAgents } from '#lib/remote/agents.remote.ts';
    import { getChats } from '#lib/remote/chats.remote.ts';
    import { getProjects } from '#lib/remote/projects.remote.ts';
    import { getProviders } from '#lib/remote/providers.remote.ts';
    import { getSkills } from '#lib/remote/skills.remote.ts';

    type Section = 'chat' | 'agent' | 'project' | 'skill' | 'workspace';

    const chats = $derived(await getChats());
    const agents = $derived(await getAgents());
    const projects = $derived(await getProjects());
    const skills = $derived(await getSkills());
    const providers = $derived(await getProviders());

    const path = $derived(page.url.pathname);

    const section = $derived.by<Section>(() => {
        if (path.startsWith('/agent')) return 'agent';
        if (path.startsWith('/project')) return 'project';
        if (path.startsWith('/skill')) return 'skill';
        if (path.startsWith('/chat')) return 'chat';
        return 'workspace';
    });

    const itemId = $derived.by(() => {
        for (const prefix of ['/chat/', '/agent/', '/project/', '/skill/']) {
            if (path.startsWith(prefix)) return path.slice(prefix.length).split('/')[0] ?? '';
        }
        return '';
    });

    const currentChat = $derived(
        section === 'chat' && itemId ? (chats.find((chat) => chat.id === itemId) ?? null) : null
    );
    const currentAgent = $derived(
        section === 'agent' && itemId ? (agents.find((agent) => agent.id === itemId) ?? null) : null
    );
    const currentProject = $derived(
        section === 'project' && itemId ? (projects.find((project) => project.id === itemId) ?? null) : null
    );
    const currentSkill = $derived(
        section === 'skill' && itemId ? (skills.find((skill) => skill.id === itemId) ?? null) : null
    );

    const chatAgent = $derived(
        currentChat ? (agents.find((agent) => agent.id === currentChat.agent_id) ?? agents[0] ?? null) : null
    );
    const projectAgent = $derived(
        currentProject?.default_agent_id
            ? (agents.find((agent) => agent.id === currentProject.default_agent_id) ?? null)
            : null
    );
    const activeAgent = $derived(
        section === 'agent' ? currentAgent : section === 'chat' ? chatAgent : section === 'project' ? projectAgent : null
    );
    const activeProvider = $derived(
        activeAgent
            ? (providers.find((provider) => provider.id === activeAgent.provider_id) ??
              providers.find((provider) => provider.isDefault) ??
              providers[0] ??
              null)
            : null
    );
    const assignedSkills = $derived(
        activeAgent ? skills.filter((skill) => activeAgent.skillIds.includes(skill.id)) : []
    );
    const skillPreview = $derived.by(() => {
        if (!currentSkill) return '';
        try {
            const config = JSON.parse(currentSkill.config || '{}');
            if (currentSkill.kind === 'prompt') {
                return typeof config.prompt === 'string' ? config.prompt : '';
            }
            if (currentSkill.kind === 'webhook') {
                return `${config.method ?? 'POST'} ${config.url ?? ''}`.trim();
            }
            return JSON.stringify(config);
        } catch {
            return currentSkill.config;
        }
    });

    const header = $derived.by(() => {
        switch (section) {
            case 'chat':
                return { label: 'Chat info', icon: MessagesCircle };
            case 'agent':
                return { label: 'Agent', icon: Bot };
            case 'project':
                return { label: 'Project', icon: FolderKanban };
            case 'skill':
                return { label: 'Skill', icon: Wrench };
            default:
                return { label: 'Workspace', icon: Info };
        }
    });
</script>

<aside class="hidden w-60 shrink-0 flex-col border-l border-border bg-surface xl:flex">
    <div class="flex items-center gap-2 border-b border-border px-3 py-2.5">
        <header.icon class="size-4 shrink-0 text-muted" />
        <span class="text-sm font-semibold text-fg">{header.label}</span>
    </div>

    <div class="flex flex-1 flex-col gap-4 overflow-y-auto p-3">
        {#if section === 'chat'}
            {#if currentChat}
                <section>
                    <p class="text-[10px] font-semibold uppercase tracking-wide text-muted">แชท</p>
                    <h2 class="mt-1 truncate text-sm font-semibold text-fg">{currentChat.title}</h2>
                </section>

                {#if activeAgent}
                    <section class="rounded-xl border border-border bg-bg p-3">
                        <p class="text-[10px] font-semibold uppercase tracking-wide text-muted">Agent</p>
                        <div class="mt-2 flex items-start gap-2">
                            <div class="flex size-8 shrink-0 items-center justify-center rounded-lg bg-accent/15 text-accent">
                                <Bot class="size-4" />
                            </div>
                            <div class="min-w-0 flex-1">
                                <a
                                    href={`/agent/${activeAgent.id}`}
                                    class="block truncate text-xs font-semibold text-fg hover:text-accent"
                                >
                                    {activeAgent.name}
                                </a>
                                <p class="mt-0.5 truncate text-[10px] text-muted">
                                    {activeProvider?.name ?? 'Provider'} · default {activeAgent.model}
                                </p>
                            </div>
                        </div>
                        <div class="mt-3 flex flex-wrap gap-1">
                            <Badge variant="default">temp {activeAgent.temperature}</Badge>
                            <Badge variant="default">{activeAgent.max_steps} steps</Badge>
                        </div>
                    </section>
                {/if}

                {#if currentChat.project_id}
                    {@const project = projects.find((item) => item.id === currentChat.project_id)}
                    {#if project}
                        <section>
                            <p class="text-[10px] font-semibold uppercase tracking-wide text-muted">Project</p>
                            <a
                                href={`/project/${project.id}`}
                                class="mt-1 flex items-center gap-2 rounded-lg px-2 py-1.5 text-xs text-fg hover:bg-surface-2"
                            >
                                <FolderKanban class="size-3.5 text-muted" />
                                <span class="truncate">{project.name}</span>
                            </a>
                        </section>
                    {/if}
                {/if}

                {#if activeAgent}
                    <section>
                        <p class="text-[10px] font-semibold uppercase tracking-wide text-muted">
                            Tools & prompts ({assignedSkills.length})
                        </p>
                        {#if assignedSkills.length === 0}
                            <p class="mt-1 text-[11px] text-muted">Agent นี้ยังไม่ได้ผูก skill</p>
                        {:else}
                            <div class="mt-1 flex flex-col gap-0.5">
                                {#each assignedSkills as skill (skill.id)}
                                    <a
                                        href={`/skill/${skill.id}`}
                                        class="flex items-center gap-2 rounded-lg px-2 py-1.5 text-xs text-fg hover:bg-surface-2"
                                    >
                                        {#if skill.kind === 'prompt'}
                                            <Sparkles class="size-3.5 text-amber-500" />
                                        {:else}
                                            <Wrench class="size-3.5 text-accent" />
                                        {/if}
                                        <span class="truncate">{skill.name}</span>
                                    </a>
                                {/each}
                            </div>
                        {/if}
                    </section>
                {/if}
            {:else}
                <div class="rounded-xl border border-dashed border-border p-4 text-center text-[11px] text-muted">
                    เลือกแชทจาก Sidebar ซ้ายเพื่อดูข้อมูล
                </div>
            {/if}
        {:else if section === 'agent'}
            {#if currentAgent}
                <section>
                    <p class="text-[10px] font-semibold uppercase tracking-wide text-muted">รายละเอียด</p>
                    <h2 class="mt-1 text-sm font-semibold text-fg">{currentAgent.name}</h2>
                    {#if currentAgent.description}
                        <p class="mt-1 text-[11px] leading-relaxed text-muted">{currentAgent.description}</p>
                    {/if}
                </section>

                <section class="rounded-xl border border-border bg-bg p-3">
                    <p class="text-[10px] font-semibold uppercase tracking-wide text-muted">Model</p>
                    <p class="mt-1 truncate text-xs font-medium text-fg">{currentAgent.model}</p>
                    <p class="mt-0.5 truncate text-[10px] text-muted">
                        {activeProvider ? `${activeProvider.name} · ${providerKindLabel(activeProvider.kind)}` : 'Provider not found'}
                    </p>
                    <div class="mt-2 flex flex-wrap gap-1">
                        <Badge variant="default">temp {currentAgent.temperature}</Badge>
                        <Badge variant="default">{currentAgent.max_steps} steps</Badge>
                    </div>
                </section>

                <section>
                    <p class="text-[10px] font-semibold uppercase tracking-wide text-muted">
                        Tools & prompts ({assignedSkills.length})
                    </p>
                    {#if assignedSkills.length === 0}
                        <p class="mt-1 text-[11px] text-muted">ยังไม่ได้ผูก skill</p>
                    {:else}
                        <div class="mt-1 flex flex-col gap-0.5">
                            {#each assignedSkills as skill (skill.id)}
                                <a
                                    href={`/skill/${skill.id}`}
                                    class="flex items-center gap-2 rounded-lg px-2 py-1.5 text-xs text-fg hover:bg-surface-2"
                                >
                                    {#if skill.kind === 'prompt'}
                                        <Sparkles class="size-3.5 text-amber-500" />
                                    {:else}
                                        <Wrench class="size-3.5 text-accent" />
                                    {/if}
                                    <span class="truncate">{skill.name}</span>
                                </a>
                            {/each}
                        </div>
                    {/if}
                </section>

                <a
                    href={`/agent/${currentAgent.id}`}
                    class="rounded-lg border border-border px-2.5 py-1.5 text-center text-[11px] font-medium text-fg transition-colors hover:bg-surface-2"
                >
                    แก้ไข Agent
                </a>
            {:else}
                <div class="rounded-xl border border-dashed border-border p-4 text-center text-[11px] text-muted">
                    เลือก Agent จาก Sidebar ซ้าย
                </div>
            {/if}
        {:else if section === 'project'}
            {#if currentProject}
                <section>
                    <p class="text-[10px] font-semibold uppercase tracking-wide text-muted">Project</p>
                    <h2 class="mt-1 text-sm font-semibold text-fg">{currentProject.name}</h2>
                    {#if currentProject.description}
                        <p class="mt-1 text-[11px] leading-relaxed text-muted">{currentProject.description}</p>
                    {/if}
                </section>

                <section class="rounded-xl border border-border bg-bg p-3">
                    <p class="text-[10px] font-semibold uppercase tracking-wide text-muted">Default Agent</p>
                    {#if projectAgent}
                        <a
                            href={`/agent/${projectAgent.id}`}
                            class="mt-1.5 flex items-center gap-2 text-xs font-medium text-fg hover:text-accent"
                        >
                            <Bot class="size-3.5 text-accent" />
                            <span class="truncate">{projectAgent.name}</span>
                        </a>
                        <p class="mt-1 font-mono text-[10px] text-muted">{projectAgent.model}</p>
                    {:else}
                        <p class="mt-1 text-[11px] text-muted">ยังไม่ได้ตั้ง default agent</p>
                    {/if}
                </section>

                {#if currentProject.context}
                    <section>
                        <p class="text-[10px] font-semibold uppercase tracking-wide text-muted">Context</p>
                        <p class="mt-1 line-clamp-5 whitespace-pre-wrap text-[11px] leading-relaxed text-muted">
                            {currentProject.context}
                        </p>
                    </section>
                {/if}

                <a
                    href={`/project/${currentProject.id}`}
                    class="rounded-lg border border-border px-2.5 py-1.5 text-center text-[11px] font-medium text-fg transition-colors hover:bg-surface-2"
                >
                    เปิด Project
                </a>
            {:else}
                <div class="rounded-xl border border-dashed border-border p-4 text-center text-[11px] text-muted">
                    เลือก Project จาก Sidebar ซ้าย
                </div>
            {/if}
        {:else if section === 'skill'}
            {#if currentSkill}
                <section>
                    <p class="text-[10px] font-semibold uppercase tracking-wide text-muted">Skill</p>
                    <h2 class="mt-1 text-sm font-semibold text-fg">{currentSkill.name}</h2>
                    <p class="mt-1 text-[11px] leading-relaxed text-muted">{currentSkill.description}</p>
                </section>

                <section class="rounded-xl border border-border bg-bg p-3">
                    <div class="flex flex-wrap gap-1">
                        <Badge variant={currentSkill.kind === 'builtin' ? 'brand' : 'default'}>
                            {currentSkill.kind}
                        </Badge>
                        <Badge variant={currentSkill.enabled === 1 ? 'success' : 'default'}>
                            {currentSkill.enabled === 1 ? 'enabled' : 'disabled'}
                        </Badge>
                    </div>
                    {#if skillPreview}
                        <p class="mt-2 line-clamp-5 whitespace-pre-wrap break-words text-[10px] leading-relaxed text-muted">
                            {skillPreview}
                        </p>
                    {/if}
                </section>

                <a
                    href={`/skill/${currentSkill.id}`}
                    class="rounded-lg border border-border px-2.5 py-1.5 text-center text-[11px] font-medium text-fg transition-colors hover:bg-surface-2"
                >
                    แก้ไข Skill
                </a>
            {:else}
                <div class="rounded-xl border border-dashed border-border p-4 text-center text-[11px] text-muted">
                    เลือก Skill จาก Sidebar ซ้าย
                </div>
            {/if}
        {:else}
            <section>
                <p class="text-[10px] font-semibold uppercase tracking-wide text-muted">Workspace</p>
                <div class="mt-2 grid grid-cols-2 gap-2">
                    <a
                        href="/settings?tab=providers"
                        class="rounded-xl border border-border bg-bg p-2.5 transition-colors hover:border-accent/30"
                    >
                        <span class="block text-[10px] text-muted">Providers</span>
                        <span class="mt-1 block text-lg font-semibold tabular-nums text-fg">{providers.length}</span>
                    </a>
                    <a
                        href="/settings?tab=agent"
                        class="rounded-xl border border-border bg-bg p-2.5 transition-colors hover:border-accent/30"
                    >
                        <span class="block text-[10px] text-muted">Agents</span>
                        <span class="mt-1 block text-lg font-semibold tabular-nums text-fg">{agents.length}</span>
                    </a>
                    <a
                        href="/settings?tab=prompts"
                        class="rounded-xl border border-border bg-bg p-2.5 transition-colors hover:border-accent/30"
                    >
                        <span class="block text-[10px] text-muted">Prompts</span>
                        <span class="mt-1 block text-lg font-semibold tabular-nums text-fg">
                            {skills.filter((skill) => skill.kind === 'prompt').length}
                        </span>
                    </a>
                    <a
                        href="/settings?tab=tools"
                        class="rounded-xl border border-border bg-bg p-2.5 transition-colors hover:border-accent/30"
                    >
                        <span class="block text-[10px] text-muted">Tools</span>
                        <span class="mt-1 block text-lg font-semibold tabular-nums text-fg">
                            {skills.filter((skill) => skill.kind !== 'prompt').length}
                        </span>
                    </a>
                </div>
            </section>

            <section>
                <p class="text-[10px] font-semibold uppercase tracking-wide text-muted">Recent chats</p>
                {#if chats.length === 0}
                    <p class="mt-1 text-[11px] text-muted">ยังไม่มีประวัติแชท</p>
                {:else}
                    <div class="mt-1 flex flex-col gap-0.5">
                        {#each chats.slice(0, 4) as chat (chat.id)}
                            <a
                                href={`/chat/${chat.id}`}
                                class="flex items-center gap-2 rounded-lg px-2 py-1.5 text-xs text-fg hover:bg-surface-2"
                            >
                                <MessagesCircle class="size-3.5 text-muted" />
                                <span class="truncate">{chat.title}</span>
                            </a>
                        {/each}
                    </div>
                {/if}
            </section>
        {/if}
    </div>
</aside>
