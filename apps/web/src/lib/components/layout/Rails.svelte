<script lang="ts">
    import { onMount } from 'svelte';
    import { page } from '$app/state';
    import {
        Bot,
        Ellipsis,
        FolderKanban,
        MessagesCircle,
        Settings,
        Wrench
    } from '@lucide/svelte';
    import Popover from '#lib/components/ui/Popover.svelte';
    import ThemeMenu from './ThemeMenu.svelte';

    const allItems = [
        { id: 'chat', icon: MessagesCircle, href: '/chat', label: 'Chat' },
        { id: 'agent', icon: Bot, href: '/agent', label: 'Agents' },
        { id: 'skill', icon: Wrench, href: '/skill', label: 'Skills & tools' },
        { id: 'project', icon: FolderKanban, href: '/project', label: 'Projects' }
    ] as const;

    const STORAGE_KEY = 'realwor.rails.visible';

    let visibleIds = $state<string[]>(allItems.map((item) => item.id));
    let ready = $state(false);

    const path = $derived(page.url.pathname);
    const visibleItems = $derived(allItems.filter((item) => visibleIds.includes(item.id)));

    onMount(() => {
        try {
            const saved = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? 'null');
            if (Array.isArray(saved)) {
                visibleIds = allItems
                    .map((item) => item.id)
                    .filter((id) => saved.includes(id));
            }
        } catch {
            // Ignore malformed local preferences.
        }
        ready = true;
    });

    $effect(() => {
        if (!ready) return;
        try {
            localStorage.setItem(STORAGE_KEY, JSON.stringify(visibleIds));
        } catch {
            // Ignore storage errors.
        }
    });

    function active(href: string) {
        return path === href || path.startsWith(`${href}/`);
    }

    function toggleItem(id: string, checked: boolean) {
        if (checked) {
            if (!visibleIds.includes(id)) visibleIds = [...visibleIds, id];
        } else {
            visibleIds = visibleIds.filter((item) => item !== id);
        }
    }
</script>

<aside class="flex w-14 shrink-0 flex-col items-center justify-between border-r border-border bg-surface py-3">
    <div class="flex flex-col items-center gap-3">
        <a
            href="/"
            class="flex size-9 items-center justify-center rounded-xl bg-accent text-sm font-bold text-accent-fg shadow-sm"
            aria-label="Realwor home"
        >
            R
        </a>

        <nav class="flex flex-col items-center gap-1" aria-label="Main navigation">
            {#each visibleItems as item (item.id)}
                <a
                    href={item.href}
                    title={item.label}
                    aria-label={item.label}
                    aria-current={active(item.href) ? 'page' : undefined}
                    class="flex size-9 items-center justify-center rounded-xl transition-colors {active(item.href)
                        ? 'bg-accent/15 text-accent'
                        : 'text-muted hover:bg-surface-2 hover:text-fg'}"
                >
                    <item.icon class="size-4.5" />
                </a>
            {/each}
        </nav>
    </div>

    <div class="flex flex-col items-center gap-1">
        <Popover side="top" align="start" class="w-9">
            {#snippet trigger({ toggle, open })}
                <button
                    type="button"
                    onclick={() => toggle()}
                    title="Customize rail"
                    aria-label="เลือกไอคอนที่จะแสดงบน Rail"
                    aria-expanded={open}
                    class="flex size-9 items-center justify-center rounded-xl transition-colors {open
                        ? 'bg-surface-2 text-fg'
                        : 'text-muted hover:bg-surface-2 hover:text-fg'}"
                >
                    <Ellipsis class="size-4.5" />
                </button>
            {/snippet}

            {#snippet children()}
                <div class="w-56 px-0.5 pb-0.5">
                    <div class="px-1.5 pb-1 pt-1 text-[10px] font-semibold uppercase tracking-wide text-muted">
                        แสดงบน Rail
                    </div>
                    {#each allItems as item (item.id)}
                        <label
                            class="flex cursor-pointer items-center justify-between gap-2 rounded-lg px-2 py-1.5 text-xs text-fg transition-colors hover:bg-surface-2/70"
                        >
                            <span class="flex items-center gap-2">
                                <item.icon class="size-3.5 text-muted" />
                                <span>{item.label}</span>
                            </span>
                            <input
                                type="checkbox"
                                checked={visibleIds.includes(item.id)}
                                onchange={(event) => toggleItem(item.id, event.currentTarget.checked)}
                                class="size-3.5 cursor-pointer rounded border-border"
                                style="accent-color: var(--color-accent);"
                            />
                        </label>
                    {/each}
                </div>
            {/snippet}
        </Popover>

        <ThemeMenu />

        <a
            href="/settings"
            title="Settings"
            aria-label="Settings"
            aria-current={active('/settings') ? 'page' : undefined}
            class="flex size-9 items-center justify-center rounded-xl transition-colors {active('/settings')
                ? 'bg-accent/15 text-accent'
                : 'text-muted hover:bg-surface-2 hover:text-fg'}"
        >
            <Settings class="size-4.5" />
        </a>
    </div>
</aside>
