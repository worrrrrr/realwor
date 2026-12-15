<script lang="ts">
    import type { HTMLInputAttributes } from 'svelte/elements';

    interface Props extends HTMLInputAttributes {
        label?: string;
        error?: string;
        value?: string | number;
        class?: string;
    }

    let {
        label,
        error,
        value = $bindable(''),
        id = crypto.randomUUID(),
        class: className = '',
        ...rest
    }: Props = $props();
</script>

<div class="flex flex-col gap-1.5">
    {#if label}
        <label for={id} class="text-xs font-medium text-fg">{label}</label>
    {/if}
    <input
        {id}
        bind:value
        class="h-9 w-full rounded-lg border bg-bg px-3 text-sm text-fg placeholder:text-muted transition-colors focus:outline-none focus:ring-2 focus:ring-accent disabled:cursor-not-allowed disabled:opacity-50 {error
            ? 'border-red-500/60'
            : 'border-border hover:border-muted/50'} {className}"
        {...rest}
    />
    {#if error}
        <p class="text-xs text-red-500">{error}</p>
    {/if}
</div>