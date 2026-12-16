<script lang="ts">
    import {
        ChevronDown,
        ChevronRight,
        CircleAlert,
        CircleCheck,
        Info,
        LoaderCircle,
        Sparkles,
        Wrench
    } from '@lucide/svelte';
    import CodeBlock from './CodeBlock.svelte';
    import type { TraceStep } from '#lib/types.ts';

    interface Props {
        steps: TraceStep[];
        title?: string;
        class?: string;
    }

    let { steps, title, class: className = '' }: Props = $props();
    let expanded = $state<Record<number, boolean>>({});

    function hasDetails(step: TraceStep) {
        return step.input !== undefined || step.output !== undefined || step.error !== undefined;
    }

    function pretty(value: unknown): string {
        if (typeof value === 'string') return value;
        try {
            return JSON.stringify(value, null, 2) ?? String(value);
        } catch {
            return String(value);
        }
    }

    function toggle(index: number) {
        expanded[index] = !expanded[index];
    }
</script>

<div class="flex flex-col gap-2 {className}">
    {#if title}
        <div class="text-xs font-semibold text-fg">{title}</div>
    {/if}

    {#each steps as step, index (step.id ?? index)}
        {@const open = expanded[index] ?? false}
        {@const details = hasDetails(step)}
        <div class="rounded-xl border border-border bg-bg/70 text-xs">
            <button
                type="button"
                onclick={() => details && toggle(index)}
                class="flex w-full items-center justify-between gap-2 px-3 py-2 text-left transition-colors {details
                    ? 'hover:bg-surface-2/60 cursor-pointer'
                    : 'cursor-default'}"
            >
                <span class="flex min-w-0 items-center gap-2 font-medium text-fg">
                    {#if step.kind === 'tool'}
                        <Wrench class="size-3.5 shrink-0 text-accent" />
                    {:else if step.kind === 'reasoning'}
                        <Sparkles class="size-3.5 shrink-0 text-amber-500" />
                    {:else}
                        <Info class="size-3.5 shrink-0 text-muted" />
                    {/if}
                    <span class="truncate">{step.title}</span>
                    {#if step.subtitle}
                        <span class="truncate text-[11px] font-normal text-muted">{step.subtitle}</span>
                    {/if}
                </span>
                <span class="flex shrink-0 items-center gap-1.5 text-muted">
                    {#if step.status === 'success'}
                        <CircleCheck class="size-3.5 text-emerald-500" />
                        <span class="text-emerald-500">สำเร็จ</span>
                    {:else if step.status === 'error'}
                        <CircleAlert class="size-3.5 text-red-500" />
                        <span class="text-red-500">ผิดพลาด</span>
                    {:else if step.status === 'running'}
                        <LoaderCircle class="size-3.5 animate-spin text-amber-500" />
                        <span class="text-amber-500">กำลังทำงาน</span>
                    {/if}
                    {#if details}
                        {#if open}
                            <ChevronDown class="size-3.5" />
                        {:else}
                            <ChevronRight class="size-3.5" />
                        {/if}
                    {/if}
                </span>
            </button>

            {#if open}
                <div class="flex flex-col gap-2 border-t border-border p-3">
                    {#if step.input !== undefined}
                        <CodeBlock
                            code={pretty(step.input)}
                            language={typeof step.input === 'string' ? '' : 'json'}
                            title="Input"
                        />
                    {/if}
                    {#if step.output !== undefined}
                        <CodeBlock
                            code={pretty(step.output)}
                            language={typeof step.output === 'string' ? '' : 'json'}
                            title="Output"
                        />
                    {/if}
                    {#if step.error}
                        <div class="rounded-lg bg-red-500/10 p-2 text-red-500">{step.error}</div>
                    {/if}
                </div>
            {/if}
        </div>
    {/each}
</div>
