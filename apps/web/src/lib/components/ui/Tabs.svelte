<script lang="ts">
    export interface TabItem {
        id: string;
        label: string;
    }

    interface Props {
        items: TabItem[];
        value?: string;
        onchange?: (id: string) => void;
        class?: string;
    }

    let { items = [], value = $bindable(''), onchange, class: className = '' }: Props = $props();

    function select(id: string) {
        value = id;
        onchange?.(id);
    }
</script>

<div class="inline-flex items-center gap-1 rounded-xl border border-border bg-surface p-1 {className}">
    {#each items as tab (tab.id)}
        <button
            type="button"
            onclick={() => select(tab.id)}
            class="rounded-lg px-3 py-1.5 text-xs font-medium transition-colors cursor-pointer {value ===
            tab.id
                ? 'bg-surface-2 text-fg shadow-xs'
                : 'text-muted hover:text-fg'}"
        >
            {tab.label}
        </button>
    {/each}
</div>