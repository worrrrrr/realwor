<script lang="ts" generics="T">
    import type { Snippet } from 'svelte';

    interface Props {
        items: T[];
        item: Snippet<[T, number]>;
        empty?: Snippet;
        key?: (item: T, index: number) => string | number;
        class?: string;
        itemClass?: string;
    }

    let {
        items,
        item,
        empty,
        key,
        class: className = '',
        itemClass = ''
    }: Props = $props();
</script>

<div class="flex flex-col gap-2 {className}">
    {#if items.length === 0}
        {@render empty?.()}
    {:else}
        {#each items as entry, index (key ? key(entry, index) : index)}
            <div class={itemClass}>{@render item(entry, index)}</div>
        {/each}
    {/if}
</div>
