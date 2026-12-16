<script lang="ts">
    import type { Snippet } from 'svelte';
    import Box from './Box.svelte';

    interface Props {
        title?: string;
        description?: string;
        actions?: Snippet;
        footer?: Snippet;
        padding?: 'none' | 'sm' | 'md' | 'lg';
        class?: string;
        children?: Snippet;
    }

    let {
        title,
        description,
        actions,
        footer,
        padding = 'md',
        class: className = '',
        children
    }: Props = $props();
</script>

<Box {padding} class={className}>
    {#if title || description || actions}
        <div class="mb-4 flex items-start justify-between gap-3">
            <div class="min-w-0">
                {#if title}
                    <h3 class="text-sm font-semibold text-fg">{title}</h3>
                {/if}
                {#if description}
                    <p class="mt-1 text-xs leading-relaxed text-muted">{description}</p>
                {/if}
            </div>
            {#if actions}
                <div class="flex shrink-0 items-center gap-2">{@render actions()}</div>
            {/if}
        </div>
    {/if}

    {@render children?.()}

    {#if footer}
        <div class="mt-4 border-t border-border pt-4">{@render footer()}</div>
    {/if}
</Box>
