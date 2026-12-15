<script lang="ts">
    import { page } from '$app/state';
    import { Chat } from '@ai-sdk/svelte';
    import { DefaultChatTransport, type UIMessage } from 'ai';
    import { Bot, RotateCcw } from '@lucide/svelte';
    import ChatMessage from '#lib/components/ai/ChatMessage.svelte';
    import PromptInput from '#lib/components/ai/PromptInput.svelte';
    import Badge from '#lib/components/ui/Badge.svelte';
    import { getAgents } from '#lib/remote/agents.remote.ts';
    import { getChat, syncChatMessages, updateChatSettings } from '#lib/remote/chats.remote.ts';
    import { getOllamaModels } from '#lib/remote/settings.remote.ts';
    import { toast } from '#lib/stores/toast.svelte.ts';

    const chatId = $derived(page.params.id ?? '');
    const chatData = $derived(await getChat(chatId));
    const agents = $derived(await getAgents());
    const ollama = $derived(await getOllamaModels());

    let selectedAgentId = $state('');
    let selectedModel = $state('');
    let input = $state('');

    $effect(() => {
        if (chatData?.chat) {
            selectedAgentId = chatData.chat.agent_id ?? agents[0]?.id ?? '';
        }
    });

    const agentItems = $derived(
        agents.map((a) => ({ value: a.id, label: a.name, description: a.model }))
    );
    const modelItems = $derived(ollama.models.map((m) => ({ value: m.name, label: m.name })));

    const chat = $derived.by(() => {
        const id = chatId;
        const initialMessages = (chatData?.messages ?? []) as UIMessage[];

        return new Chat({
            id,
            messages: initialMessages,
            transport: new DefaultChatTransport({
                api: '/api/chat',
                body: () => ({
                    agentId: selectedAgentId || null,
                    projectId: chatData?.chat.project_id ?? null,
                    model: selectedModel || null
                })
            }),
            onFinish: async ({ messages }) => {
                try {
                    await syncChatMessages({
                        chatId: id,
                        messages: messages.map((m) => ({
                            id: m.id,
                            role: m.role as 'user' | 'assistant' | 'system',
                            parts: m.parts
                        }))
                    });
                } catch {
                    // ignore silent sync error
                }
            },
            onError: (err) => {
                toast.error(err.message || 'เกิดข้อผิดพลาดในการเชื่อมต่อ AI Agent');
            }
        });
    });

    const isStreaming = $derived(chat.status === 'submitted' || chat.status === 'streaming');

    async function handleSend(text: string) {
        await chat.sendMessage({ text });
    }

    async function handleAgentChange(agentId: string) {
        selectedAgentId = agentId;
        if (chatId) {
            await updateChatSettings({ id: chatId, agentId: agentId || null });
        }
    }
</script>

{#if !chatData}
    <div class="flex h-full items-center justify-center p-8 text-sm text-muted">
        ไม่พบห้องแชทนี้
    </div>
{:else}
    <div class="flex h-full flex-col">
        <header class="flex items-center justify-between border-b border-border px-5 py-3">
            <div class="flex items-center gap-2.5 min-w-0">
                <Bot class="size-4 shrink-0 text-accent" />
                <h1 class="truncate text-sm font-semibold text-fg">{chatData.chat.title}</h1>
                {#if isStreaming}
                    <Badge variant="brand">กำลังตอบ...</Badge>
                {/if}
            </div>

            {#if chat.messages.length > 0 && !isStreaming}
                <button
                    type="button"
                    onclick={() => chat.regenerate()}
                    class="inline-flex items-center gap-1 rounded-lg px-2 py-1 text-xs text-muted hover:bg-surface-2 hover:text-fg cursor-pointer"
                >
                    <RotateCcw class="size-3.5" />
                    <span>สร้างคำตอบใหม่</span>
                </button>
            {/if}
        </header>

        <div class="flex-1 overflow-y-auto px-4 py-6">
            <div class="mx-auto flex max-w-3xl flex-col gap-5">
                {#if chat.messages.length === 0}
                    <div class="py-16 text-center text-sm text-muted">
                        พิมพ์ข้อความด้านล่างเพื่อเริ่มสนทนากับ Agent
                    </div>
                {:else}
                    {#each chat.messages as message (message.id)}
                        <ChatMessage {message} />
                    {/each}
                {/if}
            </div>
        </div>

        <div class="border-t border-border bg-bg/90 p-4">
            <div class="mx-auto max-w-3xl">
                <PromptInput
                    bind:value={input}
                    streaming={isStreaming}
                    agents={agentItems}
                    bind:selectedAgentId
                    models={modelItems}
                    bind:selectedModel
                    onsubmit={handleSend}
                    onstop={() => chat.stop()}
                    onagentchange={handleAgentChange}
                />
            </div>
        </div>
    </div>
{/if}