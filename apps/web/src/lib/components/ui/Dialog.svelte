<script lang="ts">
    import type { Snippet } from 'svelte';
    import { X } from '@lucide/svelte';

    interface Props {
        open?: boolean;
        title?: string;
        description?: string;
        children?: Snippet;
        footer?: Snippet;
        size?: 'md' | 'lg';
    }

    let { open = $bindable(false), title, description, children, footer, size = 'md' }: Props = $props();
    let dialogEl: HTMLDialogElement | undefined = $state();

    $effect(() => {
        if (!dialogEl) return;
        if (open && !dialogEl.open) {
            dialogEl.showModal();
        } else if (!open && dialogEl.open) {
            dialogEl.close();
        }
    });

    function handleBackdropClick(e: MouseEvent) {
        if (e.target === dialogEl) {
            open = false;
        }
    }

    const sizeClasses: Record<'md' | 'lg', string> = {
        md: 'max-w-md',
        lg: 'max-w-2xl'
    };
</script>

<dialog
    bind:this={dialogEl}
    onclose={() => (open = false)}
    onclick={handleBackdropClick}
    class="m-auto max-h-[90vh] w-full overflow-y-auto rounded-2xl border border-border bg-surface p-0 text-fg shadow-2xl backdrop:bg-black/60 backdrop:backdrop-blur-xs {sizeClasses[size]}"
>
    <div class="flex flex-col gap-4 p-5">
        <div class="flex items-start justify-between gap-3">
            <div>
                {#if title}
                    <h2 class="text-base font-semibold text-fg">{title}</h2>
                {/if}
                {#if description}
                    <p class="mt-0.5 text-xs text-muted">{description}</p>
                {/if}
            </div>
            <button
                type="button"
                onclick={() => (open = false)}
                class="rounded-lg p-1 text-muted transition-colors hover:bg-surface-2 hover:text-fg cursor-pointer"
                aria-label="ปิดหน้าต่าง"
            >
                <X class="size-4" />
            </button>
        </div>

        <div>
            {@render children?.()}
        </div>

        {#if footer}
            <div class="flex items-center justify-end gap-2 border-t border-border pt-3">
                {@render footer()}
            </div>
        {/if}
    </div>
</dialog>
