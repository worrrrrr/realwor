<script lang="ts">
    import type { Snippet } from 'svelte';

    interface Props {
        title: string;
        subtitle?: string;
        active?: boolean;
        href?: string;
        onclick?: (event: MouseEvent) => void;
        leading?: Snippet;
        trailing?: Snippet;
        class?: string;
    }

    let {
        title,
        subtitle,
        active = false,
        href,
        onclick,
        leading,
        trailing,
        class: className = ''
    }: Props = $props();

    const baseClass = $derived(
        `group flex w-full items-center gap-2.5 rounded-lg px-2.5 py-2 text-left text-sm transition-colors ${
            active
                ? 'bg-surface-2 text-fg'
                : 'text-muted hover:bg-surface-2/60 hover:text-fg'
        } ${className}`
    );
</script>

{#if href}
    <a {href} class={baseClass} {onclick}>
        {#if leading}
            <span class="shrink-0">{@render leading()}</span>
        {/if}
        <span class="min-w-0 flex-1">
            <span class="block truncate font-medium">{title}</span>
            {#if subtitle}
                <span class="block truncate text-xs text-muted">{subtitle}</span>
            {/if}
        </span>
        {#if trailing}
            <span class="shrink-0">{@render trailing()}</span>
        {/if}
    </a>
{:else if onclick}
    <button type="button" class="{baseClass} cursor-pointer" {onclick}>
        {#if leading}
            <span class="shrink-0">{@render leading()}</span>
        {/if}
        <span class="min-w-0 flex-1">
            <span class="block truncate font-medium">{title}</span>
            {#if subtitle}
                <span class="block truncate text-xs text-muted">{subtitle}</span>
            {/if}
        </span>
        {#if trailing}
            <span class="shrink-0">{@render trailing()}</span>
        {/if}
    </button>
{:else}
    <div class={baseClass}>
        {#if leading}
            <span class="shrink-0">{@render leading()}</span>
        {/if}
        <div class="min-w-0 flex-1">
            <div class="truncate font-medium">{title}</div>
            {#if subtitle}
                <div class="truncate text-xs text-muted">{subtitle}</div>
            {/if}
        </div>
        {#if trailing}
            <span class="shrink-0">{@render trailing()}</span>
        {/if}
    </div>
{/if}