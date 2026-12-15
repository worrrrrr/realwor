<script lang="ts">
    import type { Snippet } from 'svelte';

    interface Props {
        open?: boolean;
        align?: 'start' | 'end';
        side?: 'bottom' | 'top';
        class?: string;
        trigger: Snippet<[{ toggle: () => void; open: boolean }]>;
        children: Snippet<[{ close: () => void }]>;
    }

    let {
        open = $bindable(false),
        align = 'start',
        side = 'bottom',
        class: className = '',
        trigger,
        children
    }: Props = $props();

    let containerEl: HTMLDivElement | undefined = $state();

    function toggle() {
        open = !open;
    }

    function close() {
        open = false;
    }

    $effect(() => {
        if (!open) return;

        function handlePointerDown(e: PointerEvent) {
            if (containerEl && !containerEl.contains(e.target as Node)) {
                open = false;
            }
        }

        function handleKeyDown(e: KeyboardEvent) {
            if (e.key === 'Escape') {
                open = false;
            }
        }

        window.addEventListener('pointerdown', handlePointerDown);
        window.addEventListener('keydown', handleKeyDown);

        return () => {
            window.removeEventListener('pointerdown', handlePointerDown);
            window.removeEventListener('keydown', handleKeyDown);
        };
    });

    const positionClasses = $derived(
        `${side === 'top' ? 'bottom-full mb-1.5' : 'top-full mt-1.5'} ${
            align === 'end' ? 'right-0' : 'left-0'
        }`
    );
</script>

<div bind:this={containerEl} class="relative inline-block {className}">
    {@render trigger({ toggle, open })}

    {#if open}
        <div
            class="absolute z-50 min-w-52 rounded-xl border border-border bg-surface p-1.5 shadow-xl shadow-black/30 {positionClasses}"
        >
            {@render children({ close })}
        </div>
    {/if}
</div>