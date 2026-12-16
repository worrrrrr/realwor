<script lang="ts">
    import { page } from '$app/state';
    import { Chat as ChatClient } from '@ai-sdk/svelte';
    import { DefaultChatTransport, type UIMessage } from 'ai';
    import ChatView from '#lib/components/ai/Chat.svelte';
    import { getAgents } from '#lib/remote/agents.remote.ts';
    import { getChat, syncChatMessages, updateChatSettings } from '#lib/remote/chats.remote.ts';
    import { getProviderModels, getProviders } from '#lib/remote/providers.remote.ts';
    import { toast } from '#lib/stores/toast.svelte.ts';

    const chatId = $derived(page.params.id ?? '');
    const chatData = $derived(await getChat(chatId));
    const agents = $derived(await getAgents());
    const providers = $derived(await getProviders());

    let selectedAgentId = $state('');
    let selectedModel = $state('');

    $effect(() => {
        if (chatData?.chat) {
            selectedAgentId = chatData.chat.agent_id ?? agents[0]?.id ?? '';
        }
    });

    const agentItems = $derived(
        agents.map((agent) => ({ value: agent.id, label: agent.name, description: agent.model }))
    );
    const selectedAgent = $derived(agents.find((agent) => agent.id === selectedAgentId) ?? null);
    const providerId = $derived(
        selectedAgent?.provider_id ?? providers.find((provider) => provider.isDefault)?.id ?? providers[0]?.id ?? ''
    );
    const providerModels = $derived(await getProviderModels(providerId || ''));
    const selectedProvider = $derived(providers.find((provider) => provider.id === providerId) ?? null);
    const modelItems = $derived(
        [
            ...new Set([
                ...(selectedModel ? [selectedModel] : []),
                ...(selectedAgent?.model ? [selectedAgent.model] : []),
                ...providerModels.models.map((model) => model.id)
            ])
        ].map((item) => ({ value: item, label: item }))
    );
    const subtitle = $derived(
        [selectedAgent?.name, selectedProvider?.name, selectedModel || selectedAgent?.model]
            .filter(Boolean)
            .join(' · ') || undefined
    );

    $effect(() => {
        if (selectedModel) return;
        if (!providerModels.connected || providerModels.providerId !== providerId) return;
        if (selectedAgent?.model && providerModels.models.some((model) => model.id === selectedAgent.model)) {
            return;
        }
        if (providerModels.models.length > 0) {
            selectedModel = providerModels.models[0].id;
        }
    });

    const chatClient = $derived.by(() => {
        const id = chatId;
        const initialMessages = (chatData?.messages ?? []) as UIMessage[];

        return new ChatClient({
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
                        messages: messages.map((message) => ({
                            id: message.id,
                            role: message.role as 'user' | 'assistant' | 'system',
                            parts: message.parts
                        }))
                    });
                } catch {
                    // The next page load will retry from the persisted transcript.
                }
            },
            onError: (error) => {
                toast.error(error.message || 'เกิดข้อผิดพลาดในการเชื่อมต่อ AI Agent');
            }
        });
    });

    const isStreaming = $derived(
        chatClient.status === 'submitted' || chatClient.status === 'streaming'
    );

    async function handleSend(text: string) {
        await chatClient.sendMessage({ text });
    }

    async function handleAgentChange(agentId: string) {
        selectedAgentId = agentId;
        selectedModel = '';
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
    <ChatView
        title={chatData.chat.title}
        {subtitle}
        messages={chatClient.messages}
        streaming={isStreaming}
        agents={agentItems}
        models={modelItems}
        bind:selectedAgentId
        bind:selectedModel
        onSend={handleSend}
        onStop={() => chatClient.stop()}
        onRegenerate={() => chatClient.regenerate()}
        onAgentChange={handleAgentChange}
        onModelChange={(model) => (selectedModel = model)}
        emptyTitle="เริ่มสนทนากับ Agent"
        emptyDescription="พิมพ์คำถามหรือคำสั่งด้านล่าง — Agent จะใช้ tools และ prompts ตามที่ตั้งค่าไว้"
    />
{/if}
