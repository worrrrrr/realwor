<script lang="ts">
    import { Bot, RotateCcw } from '@lucide/svelte';
    import type { UIMessage } from 'ai';
    import type { ComboboxItem } from '#lib/components/ui/Combobox.svelte';
    import Badge from '#lib/components/ui/Badge.svelte';
    import ChatMessage from './ChatMessage.svelte';
    import PromptInput from './PromptInput.svelte';

    interface Props {
        messages: UIMessage[];
        title?: string;
        subtitle?: string;
        streaming?: boolean;
        agents?: ComboboxItem[];
        selectedAgentId?: string;
        models?: ComboboxItem[];
        selectedModel?: string;
        emptyTitle?: string;
        emptyDescription?: string;
        class?: string;
        onSend: (text: string) => void | Promise<void>;
        onStop?: () => void;
        onRegenerate?: () => void;
        onAgentChange?: (agentId: string) => void;
        onModelChange?: (model: string) => void;
    }

    let {
        messages,
        title,
        subtitle,
        streaming = false,
        agents = [],
        selectedAgentId = $bindable(''),
        models = [],
        selectedModel = $bindable(''),
        emptyTitle = 'เริ่มสนทนา',
        emptyDescription = 'พิมพ์ข้อความด้านล่างเพื่อคุยกับ Agent',
        class: className = '',
        onSend,
        onStop,
        onRegenerate,
        onAgentChange,
        onModelChange
    }: Props = $props();

    let draft = $state('');

    function handleSend(text: string) {
        void onSend(text);
    }
</script>

<div class="flex h-full min-h-0 flex-col {className}">
    {#if title || subtitle || streaming || (onRegenerate && messages.length > 0)}
        <header class="flex items-center justify-between gap-3 border-b border-border px-5 py-3">
            <div class="flex min-w-0 items-center gap-2.5">
                <Bot class="size-4 shrink-0 text-accent" />
                <div class="min-w-0">
                    {#if title}
                        <h1 class="truncate text-sm font-semibold text-fg">{title}</h1>
                    {/if}
                    {#if subtitle}
                        <p class="truncate text-[11px] text-muted">{subtitle}</p>
                    {/if}
                </div>
                {#if streaming}
                    <Badge variant="brand">กำลังตอบ...</Badge>
                {/if}
            </div>

            {#if onRegenerate && messages.length > 0 && !streaming}
                <button
                    type="button"
                    onclick={onRegenerate}
                    class="inline-flex shrink-0 items-center gap-1 rounded-lg px-2 py-1 text-xs text-muted hover:bg-surface-2 hover:text-fg"
                >
                    <RotateCcw class="size-3.5" />
                    <span>สร้างคำตอบใหม่</span>
                </button>
            {/if}
        </header>
    {/if}

    <div class="min-h-0 flex-1 overflow-y-auto px-4 py-6">
        <div class="mx-auto flex max-w-3xl flex-col gap-5">
            {#if messages.length === 0}
                <div class="py-16 text-center">
                    <p class="text-sm font-medium text-fg">{emptyTitle}</p>
                    <p class="mt-1 text-xs text-muted">{emptyDescription}</p>
                </div>
            {:else}
                {#each messages as message (message.id)}
                    <ChatMessage {message} />
                {/each}
            {/if}
        </div>
    </div>

    <div class="border-t border-border bg-bg/90 p-4">
        <div class="mx-auto max-w-3xl">
            <PromptInput
                bind:value={draft}
                {streaming}
                {agents}
                {models}
                bind:selectedAgentId
                bind:selectedModel
                onsubmit={handleSend}
                onstop={onStop}
                onagentchange={onAgentChange}
                onmodelchange={onModelChange}
            />
        </div>
    </div>
</div>
