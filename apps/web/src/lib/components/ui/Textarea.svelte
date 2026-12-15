<script lang="ts">
    import type { HTMLTextareaAttributes } from 'svelte/elements';

    interface Props extends HTMLTextareaAttributes {
        label?: string;
        error?: string;
        value?: string;
        class?: string;
    }

    let {
        label,
        error,
        value = $bindable(''),
        id = crypto.randomUUID(),
        rows = 4,
        class: className = '',
        ...rest
    }: Props = $props();
</script>

<div class="flex flex-col gap-1.5">
    {#if label}
        <label for={id} class="text-xs font-medium text-fg">{label}</label>
    {/if}
    <textarea
        {id}
        {rows}
        bind:value
        class="w-full rounded-lg border bg-bg px-3 py-2 text-sm text-fg placeholder:text-muted transition-colors focus:outline-none focus:ring-2 focus:ring-accent disabled:cursor-not-allowed disabled:opacity-50 {error
            ? 'border-red-500/60'
            : 'border-border hover:border-muted/50'} {className}"
        {...rest}
    ></textarea>
    {#if error}
        <p class="text-xs text-red-500">{error}</p>
    {/if}
</div>