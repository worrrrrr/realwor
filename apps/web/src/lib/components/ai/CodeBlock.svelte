<script lang="ts">
    import { Check, Copy } from '@lucide/svelte';

    interface Props {
        code: string;
        language?: string;
        title?: string;
        copyable?: boolean;
        class?: string;
    }

    let {
        code,
        language = '',
        title,
        copyable = true,
        class: className = ''
    }: Props = $props();

    let copied = $state(false);

    async function copyCode() {
        try {
            await navigator.clipboard.writeText(code);
            copied = true;
            setTimeout(() => (copied = false), 1500);
        } catch {
            copied = false;
        }
    }
</script>

<div class="overflow-hidden rounded-xl border border-border bg-bg {className}">
    {#if title || language || copyable}
        <div class="flex items-center justify-between gap-2 border-b border-border bg-surface px-3 py-1.5">
            <span class="truncate text-[11px] font-medium text-muted">{title ?? language ?? 'code'}</span>
            {#if copyable}
                <button
                    type="button"
                    onclick={copyCode}
                    class="inline-flex shrink-0 items-center gap-1 rounded px-1.5 py-0.5 text-[11px] text-muted transition-colors hover:bg-surface-2 hover:text-fg"
                    aria-label="คัดลอกโค้ด"
                >
                    {#if copied}
                        <Check class="size-3 text-emerald-500" />
                        <span class="text-emerald-500">คัดลอกแล้ว</span>
                    {:else}
                        <Copy class="size-3" />
                        <span>คัดลอก</span>
                    {/if}
                </button>
            {/if}
        </div>
    {/if}
    <pre class="overflow-x-auto p-3 text-xs leading-relaxed text-fg"><code>{code}</code></pre>
</div>
