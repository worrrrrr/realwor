<script lang="ts">
    import { ChevronDown, ChevronRight, CircleAlert, CircleCheck, LoaderCircle, Wrench } from '@lucide/svelte';

    interface Props {
        part: Record<string, unknown>;
    }

    let { part }: Props = $props();
    let expanded = $state(false);

    const toolName = $derived.by(() => {
        if (typeof part.toolName === 'string') return part.toolName;
        if (typeof part.type === 'string' && part.type.startsWith('tool-')) {
            return part.type.slice(5);
        }
        return 'tool';
    });

    const status = $derived(String(part.state ?? 'input-available'));
    const isDone = $derived(status === 'output-available');
    const isError = $derived(status === 'output-error');
</script>

<div class="my-1.5 rounded-xl border border-border bg-bg/70 text-xs">
    <button
        type="button"
        onclick={() => (expanded = !expanded)}
        class="flex w-full items-center justify-between gap-2 px-3 py-2 text-left transition-colors hover:bg-surface-2/60 cursor-pointer"
    >
        <span class="flex items-center gap-2 font-medium text-fg">
            <Wrench class="size-3.5 text-accent" />
            <span>{toolName}</span>
        </span>
        <span class="flex items-center gap-1.5 text-muted">
            {#if isDone}
                <CircleCheck class="size-3.5 text-emerald-500" />
                <span class="text-emerald-500">สำเร็จ</span>
            {:else if isError}
                <CircleAlert class="size-3.5 text-red-500" />
                <span class="text-red-500">ผิดพลาด</span>
            {:else}
                <LoaderCircle class="size-3.5 animate-spin text-amber-500" />
                <span class="text-amber-500">กำลังทำงาน</span>
            {/if}
            {#if expanded}
                <ChevronDown class="size-3.5" />
            {:else}
                <ChevronRight class="size-3.5" />
            {/if}
        </span>
    </button>

    {#if expanded}
        <div class="border-t border-border p-3 flex flex-col gap-2 font-mono text-[11px]">
            {#if part.input !== undefined}
                <div>
                    <div class="mb-1 text-muted">Input</div>
                    <pre class="overflow-x-auto rounded-lg bg-surface p-2 text-fg">{JSON.stringify(part.input, null, 2)}</pre>
                </div>
            {/if}
            {#if part.output !== undefined}
                <div>
                    <div class="mb-1 text-muted">Output</div>
                    <pre class="overflow-x-auto rounded-lg bg-surface p-2 text-emerald-500">{JSON.stringify(part.output, null, 2)}</pre>
                </div>
            {/if}
            {#if part.errorText}
                <div class="rounded-lg bg-red-500/10 p-2 text-red-500">{String(part.errorText)}</div>
            {/if}
        </div>
    {/if}
</div>