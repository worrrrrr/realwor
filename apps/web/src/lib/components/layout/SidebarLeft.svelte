<script lang="ts">
    import { goto } from '$app/navigation';
    import { page } from '$app/state';
    import {
        Bot,
        Cloud,
        FolderKanban,
        MessageSquare,
        Plus,
        Settings,
        Sparkles,
        Trash,
        Wrench
    } from '@lucide/svelte';
    import Button from '#lib/components/ui/Button.svelte';
    import { getAgents } from '#lib/remote/agents.remote.ts';
    import { createChat, deleteChat, getChats } from '#lib/remote/chats.remote.ts';
    import { getProjects } from '#lib/remote/projects.remote.ts';
    import { getSkills } from '#lib/remote/skills.remote.ts';
    import { toast } from '#lib/stores/toast.svelte.ts';

    type Section = 'chat' | 'agent' | 'project' | 'skill' | 'settings';

    const chats = $derived(await getChats());
    const agents = $derived(await getAgents());
    const projects = $derived(await getProjects());
    const skills = $derived(await getSkills());

    const path = $derived(page.url.pathname);
    const currentTab = $derived(page.url.searchParams.get('tab') ?? 'general');

    const section = $derived.by<Section>(() => {
        if (path.startsWith('/agent')) return 'agent';
        if (path.startsWith('/project')) return 'project';
        if (path.startsWith('/skill')) return 'skill';
        if (path.startsWith('/settings')) return 'settings';
        return 'chat';
    });

    const sectionInfo = $derived.by(() => {
        switch (section) {
            case 'agent':
                return {
                    label: 'Agents',
                    icon: Bot,
                    count: agents.length,
                    actionHref: '/agent'
                };
            case 'project':
                return {
                    label: 'Projects',
                    icon: FolderKanban,
                    count: projects.length,
                    actionHref: '/project'
                };
            case 'skill':
                return {
                    label: 'Skills',
                    icon: Wrench,
                    count: skills.length,
                    actionHref: '/skill'
                };
            case 'settings':
                return {
                    label: 'Settings',
                    icon: Settings,
                    count: 5,
                    actionHref: null
                };
            default:
                return {
                    label: 'Chats',
                    icon: MessageSquare,
                    count: chats.length,
                    actionHref: null
                };
        }
    });

    const settingsLinks = [
        { id: 'general', label: 'General', icon: Settings },
        { id: 'providers', label: 'Providers', icon: Cloud },
        { id: 'agent', label: 'Agent', icon: Bot },
        { id: 'prompts', label: 'Prompts', icon: Sparkles },
        { id: 'tools', label: 'Tools', icon: Wrench }
    ];

    let creating = $state(false);

    function isActive(href: string) {
        return path === href || path.startsWith(`${href}/`);
    }

    async function newChat() {
        creating = true;
        try {
            const result = await createChat({ title: 'แชทใหม่' });
            await goto(`/chat/${result.id}`);
        } catch (error) {
            toast.error(error instanceof Error ? error.message : 'สร้างแชทไม่สำเร็จ');
        } finally {
            creating = false;
        }
    }

    async function removeChat(id: string) {
        try {
            await deleteChat(id);
            if (path === `/chat/${id}`) {
                await goto('/chat');
            }
        } catch (error) {
            toast.error(error instanceof Error ? error.message : 'ลบแชทไม่สำเร็จ');
        }
    }
</script>

<aside class="hidden w-64 shrink-0 flex-col border-r border-border bg-surface md:flex">
    <div class="flex items-center justify-between gap-2 border-b border-border px-3 py-2.5">
        <div class="flex min-w-0 items-center gap-2">
            <sectionInfo.icon class="size-4 shrink-0 text-muted" />
            <span class="truncate text-sm font-semibold text-fg">{sectionInfo.label}</span>
            <span class="rounded-md bg-surface-2 px-1.5 py-0.5 text-[10px] tabular-nums text-muted">
                {sectionInfo.count}
            </span>
        </div>

        {#if section === 'chat'}
            <Button size="sm" variant="secondary" loading={creating} onclick={newChat} title="เริ่มแชทใหม่">
                {#if !creating}
                    <Plus class="size-3.5" />
                {/if}
                <span>ใหม่</span>
            </Button>
        {:else if sectionInfo.actionHref}
            <a
                href={sectionInfo.actionHref}
                title={`จัดการ ${sectionInfo.label}`}
                aria-label={`จัดการ ${sectionInfo.label}`}
                class="flex size-7 shrink-0 items-center justify-center rounded-lg border border-border text-muted transition-colors hover:bg-surface-2 hover:text-fg"
            >
                <Plus class="size-3.5" />
            </a>
        {/if}
    </div>

    <div class="flex-1 overflow-y-auto p-1.5">
        {#if section === 'chat'}
            {#if chats.length === 0}
                <div class="rounded-xl border border-dashed border-border px-3 py-8 text-center text-[11px] text-muted">
                    ยังไม่มีประวัติแชท
                </div>
            {:else}
                {#each chats as chat (chat.id)}
                    <div class="group flex items-center gap-0.5 rounded-lg">
                        <a
                            href={`/chat/${chat.id}`}
                            class="flex min-w-0 flex-1 items-center gap-2 rounded-lg px-2 py-1.5 transition-colors {isActive(
                                `/chat/${chat.id}`
                            )
                                ? 'bg-surface-2 text-fg'
                                : 'text-muted hover:bg-surface-2/70 hover:text-fg'}"
                        >
                            <MessageSquare class="size-3.5 shrink-0" />
                            <span class="truncate text-xs">{chat.title}</span>
                        </a>
                        <button
                            type="button"
                            onclick={() => removeChat(chat.id)}
                            aria-label={`ลบแชท ${chat.title}`}
                            class="mr-0.5 rounded-md p-1.5 text-muted opacity-0 transition-opacity hover:bg-surface-2 hover:text-red-400 group-hover:opacity-100"
                        >
                            <Trash class="size-3.5" />
                        </button>
                    </div>
                {/each}
            {/if}
        {:else if section === 'agent'}
            {#if agents.length === 0}
                <div class="rounded-xl border border-dashed border-border px-3 py-8 text-center text-[11px] text-muted">
                    ยังไม่มี Agent
                </div>
            {:else}
                {#each agents as agent (agent.id)}
                    <a
                        href={`/agent/${agent.id}`}
                        class="flex items-start gap-2 rounded-lg px-2 py-1.5 transition-colors {isActive(
                            `/agent/${agent.id}`
                        )
                            ? 'bg-surface-2 text-fg'
                            : 'text-muted hover:bg-surface-2/70 hover:text-fg'}"
                    >
                        <Bot class="mt-0.5 size-3.5 shrink-0" />
                        <span class="min-w-0 flex-1">
                            <span class="block truncate text-xs font-medium">{agent.name}</span>
                            <span class="block truncate font-mono text-[10px] text-muted">{agent.model}</span>
                        </span>
                    </a>
                {/each}
            {/if}
        {:else if section === 'project'}
            {#if projects.length === 0}
                <div class="rounded-xl border border-dashed border-border px-3 py-8 text-center text-[11px] text-muted">
                    ยังไม่มี Project
                </div>
            {:else}
                {#each projects as project (project.id)}
                    <a
                        href={`/project/${project.id}`}
                        class="flex items-start gap-2 rounded-lg px-2 py-1.5 transition-colors {isActive(
                            `/project/${project.id}`
                        )
                            ? 'bg-surface-2 text-fg'
                            : 'text-muted hover:bg-surface-2/70 hover:text-fg'}"
                    >
                        <FolderKanban class="mt-0.5 size-3.5 shrink-0" />
                        <span class="min-w-0 flex-1">
                            <span class="block truncate text-xs font-medium">{project.name}</span>
                            {#if project.description}
                                <span class="block truncate text-[10px] text-muted">{project.description}</span>
                            {/if}
                        </span>
                    </a>
                {/each}
            {/if}
        {:else if section === 'skill'}
            {#if skills.length === 0}
                <div class="rounded-xl border border-dashed border-border px-3 py-8 text-center text-[11px] text-muted">
                    ยังไม่มี Skill
                </div>
            {:else}
                {#each skills as skill (skill.id)}
                    <a
                        href={`/skill/${skill.id}`}
                        class="flex items-start gap-2 rounded-lg px-2 py-1.5 transition-colors {isActive(
                            `/skill/${skill.id}`
                        )
                            ? 'bg-surface-2 text-fg'
                            : 'text-muted hover:bg-surface-2/70 hover:text-fg'}"
                    >
                        {#if skill.kind === 'prompt'}
                            <Sparkles class="mt-0.5 size-3.5 shrink-0" />
                        {:else}
                            <Wrench class="mt-0.5 size-3.5 shrink-0" />
                        {/if}
                        <span class="min-w-0 flex-1">
                            <span class="flex items-center gap-1.5">
                                <span class="truncate text-xs font-medium">{skill.name}</span>
                                {#if skill.enabled !== 1}
                                    <span class="size-1.5 shrink-0 rounded-full bg-muted"></span>
                                {/if}
                            </span>
                            <span class="block truncate text-[10px] text-muted">{skill.kind}</span>
                        </span>
                    </a>
                {/each}
            {/if}
        {:else}
            {#each settingsLinks as item (item.id)}
                <a
                    href={`/settings?tab=${item.id}`}
                    class="flex items-center gap-2 rounded-lg px-2 py-1.5 text-xs transition-colors {currentTab ===
                    item.id
                        ? 'bg-surface-2 text-fg'
                        : 'text-muted hover:bg-surface-2/70 hover:text-fg'}"
                >
                    <item.icon class="size-3.5 shrink-0" />
                    <span>{item.label}</span>
                </a>
            {/each}
        {/if}
    </div>
</aside>
