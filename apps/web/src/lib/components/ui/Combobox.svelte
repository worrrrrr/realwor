<script lang="ts">
    import { Check, ChevronDown, Search, X } from '@lucide/svelte';
    import Popover from './Popover.svelte';

    export interface ComboboxItem {
        value: string;
        label: string;
        description?: string;
        disabled?: boolean;
    }

    interface Props {
        items: ComboboxItem[];
        value?: string;
        placeholder?: string;
        searchPlaceholder?: string;
        emptyText?: string;
        clearable?: boolean;
        disabled?: boolean;
        class?: string;
        onchange?: (value: string) => void;
    }

    let {
        items = [],
        value = $bindable(''),
        placeholder = 'เลือกรายการ...',
        searchPlaceholder = 'ค้นหา...',
        emptyText = 'ไม่พบรายการ',
        clearable = false,
        disabled = false,
        class: className = '',
        onchange
    }: Props = $props();

    let open = $state(false);
    let query = $state('');
    let activeIndex = $state(0);

    const selectedItem = $derived(items.find((item) => item.value === value));

    const filteredItems = $derived.by(() => {
        const q = query.trim().toLowerCase();
        if (!q) return items;
        return items.filter(
            (item) =>
                item.label.toLowerCase().includes(q) ||
                item.value.toLowerCase().includes(q) ||
                (item.description?.toLowerCase().includes(q) ?? false)
        );
    });

    $effect(() => {
        if (!open) {
            query = '';
            activeIndex = 0;
        }
    });

    function selectItem(item: ComboboxItem) {
        if (item.disabled) return;
        value = item.value;
        onchange?.(item.value);
        open = false;
    }

    function clearSelection(e: MouseEvent) {
        e.stopPropagation();
        value = '';
        onchange?.('');
    }

    function handleKeyDown(e: KeyboardEvent) {
        if (!filteredItems.length) return;
        if (e.key === 'ArrowDown') {
            e.preventDefault();
            activeIndex = (activeIndex + 1) % filteredItems.length;
        } else if (e.key === 'ArrowUp') {
            e.preventDefault();
            activeIndex = (activeIndex - 1 + filteredItems.length) % filteredItems.length;
        } else if (e.key === 'Enter') {
            e.preventDefault();
            const item = filteredItems[activeIndex];
            if (item) selectItem(item);
        }
    }
</script>

<Popover bind:open class="w-full {className}">
    {#snippet trigger({ toggle })}
        <button
            type="button"
            {disabled}
            onclick={() => !disabled && toggle()}
            class="flex h-9 w-full items-center justify-between gap-2 rounded-lg border border-border bg-surface px-3 text-left text-sm text-fg transition-colors hover:border-muted/50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent disabled:cursor-not-allowed disabled:opacity-50 cursor-pointer"
        >
            <span class="truncate {selectedItem ? 'text-fg' : 'text-muted'}">
                {selectedItem ? selectedItem.label : placeholder}
            </span>
            <span class="flex items-center gap-1 shrink-0 text-muted">
                {#if clearable && value}
                    <span
                        role="button"
                        tabindex="-1"
                        onclick={clearSelection}
                        onkeydown={() => {}}
                        class="rounded p-0.5 hover:bg-surface-2 hover:text-fg"
                    >
                        <X class="size-3.5" />
                    </span>
                {/if}
                <ChevronDown class="size-4 transition-transform {open ? 'rotate-180' : ''}" />
            </span>
        </button>
    {/snippet}

    {#snippet children()}
        <div class="flex flex-col gap-1.5 min-w-60">
            <div class="flex items-center gap-2 rounded-lg border border-border bg-bg px-2.5">
                <Search class="size-3.5 shrink-0 text-muted" />
                <input
                    type="text"
                    bind:value={query}
                    onkeydown={handleKeyDown}
                    placeholder={searchPlaceholder}
                    class="h-8 w-full bg-transparent text-xs text-fg placeholder:text-muted focus:outline-none"
                />
            </div>

            <div class="max-h-56 overflow-y-auto flex flex-col gap-0.5">
                {#if filteredItems.length === 0}
                    <div class="px-2.5 py-4 text-center text-xs text-muted">{emptyText}</div>
                {:else}
                    {#each filteredItems as item, idx (item.value)}
                        <button
                            type="button"
                            disabled={item.disabled}
                            onclick={() => selectItem(item)}
                            onmouseenter={() => (activeIndex = idx)}
                            class="flex w-full items-center justify-between gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs transition-colors cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed {idx === activeIndex
                                ? 'bg-surface-2 text-fg'
                                : 'text-muted hover:bg-surface-2/60 hover:text-fg'}"
                        >
                            <span class="min-w-0 flex-1">
                                <span class="block truncate font-medium">{item.label}</span>
                                {#if item.description}
                                    <span class="block truncate text-[11px] text-muted">{item.description}</span>
                                {/if}
                            </span>
                            {#if item.value === value}
                                <Check class="size-3.5 shrink-0 text-accent" />
                            {/if}
                        </button>
                    {/each}
                {/if}
            </div>
        </div>
    {/snippet}
</Popover>