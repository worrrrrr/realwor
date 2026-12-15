<script lang="ts">
    import { goto } from '$app/navigation';
    import { MessageSquare, Plus } from '@lucide/svelte';
    import Button from '#lib/components/ui/Button.svelte';
    import { createChat, getChats } from '#lib/remote/chats.remote.ts';

    const chats = $derived(await getChats());
    let creating = $state(false);

    async function handleNewChat() {
        creating = true;
        try {
            const res = await createChat({ title: 'New Chat' });
            await goto(`/chat/${res.id}`);
        } finally {
            creating = false;
        }
    }
</script>

<div class="mx-auto flex h-full max-w-2xl flex-col items-center justify-center gap-4 p-6 text-center">
    <div class="flex size-12 items-center justify-center rounded-2xl border border-border bg-surface text-accent">
        <MessageSquare class="size-6" />
    </div>
    <div>
        <h1 class="text-lg font-semibold text-fg">AI Agent Chat</h1>
        <p class="mt-1 text-xs text-muted">
            เลือกห้องแชทจากแถบซ้าย หรือสร้างห้องสนทนาใหม่เพื่อคุยกับ Ollama Agent
        </p>
    </div>
    <Button loading={creating} onclick={handleNewChat}>
        <Plus class="size-4" />
        <span>เริ่มแชทใหม่</span>
    </Button>

    {#if chats.length > 0}
        <div class="mt-4 flex w-full max-w-md flex-col gap-1.5 text-left">
            <div class="px-1 text-xs font-medium text-muted">แชทล่าสุด</div>
            {#each chats.slice(0, 5) as chat (chat.id)}
                <a
                    href="/chat/{chat.id}"
                    class="rounded-xl border border-border bg-surface px-3.5 py-2.5 text-sm text-fg hover:border-muted/50"
                >
                    {chat.title}
                </a>
            {/each}
        </div>
    {/if}
</div>