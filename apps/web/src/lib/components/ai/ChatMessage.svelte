<script lang="ts">
    import { Bot, Check, Copy, Sparkles } from '@lucide/svelte';
    import type { UIMessage } from 'ai';
    import CodeBlock from './CodeBlock.svelte';
    import ToolCallCard from './ToolCallCard.svelte';
    import { splitCodeFences } from './codeFence.ts';

    interface Props {
        message: UIMessage;
    }

    let { message }: Props = $props();
    let copied = $state(false);

    const isUser = $derived(message.role === 'user');

    const fullText = $derived(
        message.parts
            .filter((p): p is { type: 'text'; text: string } => p.type === 'text')
            .map((p) => p.text)
            .join('\n')
    );

    async function copyText() {
        if (!fullText) return;
        await navigator.clipboard.writeText(fullText);
        copied = true;
        setTimeout(() => (copied = false), 1500);
    }
</script>

<div class="group flex gap-3 {isUser ? 'justify-end' : 'justify-start'}">
    {#if !isUser}
        <div class="mt-1 flex size-8 shrink-0 items-center justify-center rounded-xl border border-border bg-surface text-accent">
            <Bot class="size-4" />
        </div>
    {/if}

    <div class="max-w-[82%] flex flex-col gap-1.5 {isUser ? 'items-end' : 'items-start'}">
        <div
            class="rounded-2xl px-4 py-2.5 text-sm leading-relaxed {isUser
                ? 'bg-accent text-accent-fg'
                : 'border border-border bg-surface text-fg'}"
        >
            {#each message.parts as part, i (i)}
                {#if part.type === 'text'}
                    {@const segments = splitCodeFences(part.text)}
                    {#each segments as segment, index (index)}
                        {#if segment.type === 'code'}
                            <div class="my-2">
                                <CodeBlock code={segment.text} language={segment.language} />
                            </div>
                        {:else}
                            <div class="whitespace-pre-wrap break-words">{segment.text}</div>
                        {/if}
                    {/each}
                {:else if part.type === 'reasoning'}
                    <details class="my-1.5 rounded-lg border border-border bg-bg/70 px-3 py-2 text-xs text-muted">
                        <summary class="flex items-center gap-1.5 cursor-pointer font-medium text-fg">
                            <Sparkles class="size-3.5 text-amber-500" />
                            <span>Reasoning</span>
                        </summary>
                        <div class="mt-2 whitespace-pre-wrap leading-relaxed">{part.text}</div>
                    </details>
                {:else if part.type.startsWith('tool-') || part.type === 'dynamic-tool'}
                    <ToolCallCard part={part as unknown as Record<string, unknown>} />
                {/if}
            {/each}
        </div>

        {#if !isUser && fullText}
            <button
                type="button"
                onclick={copyText}
                class="inline-flex items-center gap-1 px-1 text-[11px] text-muted opacity-0 transition-opacity hover:text-fg group-hover:opacity-100 cursor-pointer"
            >
                {#if copied}
                    <Check class="size-3 text-emerald-500" />
                    <span>คัดลอกแล้ว</span>
                {:else}
                    <Copy class="size-3" />
                    <span>คัดลอก</span>
                {/if}
            </button>
        {/if}
    </div>
</div>
