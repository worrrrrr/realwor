<script lang="ts">
    import { CircleCheck, CircleX, Info, X } from '@lucide/svelte';
    import { toast } from '#lib/stores/toast.svelte.ts';
</script>

{#if toast.items.length > 0}
    <div class="fixed right-4 bottom-4 z-50 flex w-80 flex-col gap-2">
        {#each toast.items as item (item.id)}
            <div
                class="flex items-start gap-2.5 rounded-xl border px-3.5 py-2.5 text-sm shadow-lg backdrop-blur-sm {item.type ===
                'error'
                    ? 'border-red-500/30 bg-surface text-red-500'
                    : item.type === 'success'
                        ? 'border-emerald-500/30 bg-surface text-emerald-500'
                        : 'border-border bg-surface text-fg'}"
            >
                {#if item.type === 'success'}
                    <CircleCheck class="mt-0.5 size-4 shrink-0 text-emerald-500" />
                {:else if item.type === 'error'}
                    <CircleX class="mt-0.5 size-4 shrink-0 text-red-500" />
                {:else}
                    <Info class="mt-0.5 size-4 shrink-0 text-accent" />
                {/if}

                <p class="min-w-0 flex-1 leading-snug text-fg">{item.message}</p>

                <button
                    type="button"
                    onclick={() => toast.dismiss(item.id)}
                    class="rounded p-0.5 text-muted opacity-70 transition-opacity hover:opacity-100 cursor-pointer"
                    aria-label="ปิดการแจ้งเตือน"
                >
                    <X class="size-3.5" />
                </button>
            </div>
        {/each}
    </div>
{/if}