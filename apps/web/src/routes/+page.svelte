<script lang="ts">
    import { goto } from '$app/navigation';
    import { ArrowRight, Bot, Cloud, MessageSquare, Plus, Settings, Sparkles, Wrench } from '@lucide/svelte';
    import Badge from '#lib/components/ui/Badge.svelte';
    import Button from '#lib/components/ui/Button.svelte';
    import { getChats, createChat } from '#lib/remote/chats.remote.ts';
    import { getAgents } from '#lib/remote/agents.remote.ts';
    import { getSkills } from '#lib/remote/skills.remote.ts';
    import { getProviders } from '#lib/remote/providers.remote.ts';
    import { toast } from '#lib/stores/toast.svelte.ts';

    const chats = $derived(await getChats());
    const agents = $derived(await getAgents());
    const skills = $derived(await getSkills());
    const providers = $derived(await getProviders());

    let creating = $state(false);

    const prompts = $derived(skills.filter((skill) => skill.kind === 'prompt').length);
    const tools = $derived(skills.filter((skill) => skill.kind !== 'prompt').length);
    const mainAgent = $derived(agents[0] ?? null);
    const defaultProvider = $derived(providers.find((provider) => provider.isDefault) ?? providers[0] ?? null);

    async function startChat() {
        creating = true;
        try {
            const result = await createChat({ title: 'แชทใหม่', agentId: mainAgent?.id ?? null });
            await goto(`/chat/${result.id}`);
        } catch (error) {
            toast.error(error instanceof Error ? error.message : 'สร้างแชทไม่สำเร็จ');
        } finally {
            creating = false;
        }
    }
</script>

<div class="flex h-full flex-col overflow-y-auto">
    <div class="mx-auto flex w-full max-w-5xl flex-col gap-8 p-6 md:p-10">
        <header class="flex flex-col gap-4">
            <div class="flex flex-wrap items-center gap-2">
                <Badge variant="brand">
                    <Sparkles class="size-3" />
                    Realwor AI workspace
                </Badge>
                <Badge variant={providers.length > 0 ? 'success' : 'danger'}>
                    {providers.length > 0
                        ? `${providers.length} provider${providers.length === 1 ? '' : 's'} configured`
                        : 'No provider configured'}
                </Badge>
            </div>
            <div>
                <h1 class="text-3xl font-bold tracking-tight text-fg md:text-4xl">
                    สวัสดี — จะให้ช่วยอะไรวันนี้?
                </h1>
                <p class="mt-2 max-w-2xl text-sm leading-relaxed text-muted">
                    คุยกับ AI Agent, กำหนด Instructions และเลือก Prompt/Tool ที่ใช้ได้จากที่เดียว
                    ทุกอย่างเก็บใน workspace ของคุณ
                </p>
            </div>
            <div class="flex flex-wrap items-center gap-2">
                <Button loading={creating} onclick={startChat}>
                    <Plus class="size-4" />
                    <span>เริ่มแชทใหม่</span>
                </Button>
                <a
                    href="/settings"
                    class="inline-flex h-9 items-center gap-2 rounded-lg border border-border px-3.5 text-sm font-medium text-fg transition-colors hover:bg-surface-2"
                >
                    <Settings class="size-4 text-muted" />
                    <span>ตั้งค่า Providers / Agent / Prompts / Tools</span>
                </a>
            </div>
        </header>

        <section class="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
            <a
                href="/settings?tab=providers"
                class="group rounded-2xl border border-border bg-surface p-4 transition-colors hover:border-accent/40"
            >
                <div class="flex items-center justify-between">
                    <div class="flex items-center gap-2 text-sm font-semibold text-fg">
                        <Cloud class="size-4 text-accent" />
                        Providers
                    </div>
                    <ArrowRight class="size-4 text-muted transition-transform group-hover:translate-x-0.5" />
                </div>
                <p class="mt-2 text-xs text-muted">
                    {providers.length} provider{providers.length === 1 ? '' : 's'} · {defaultProvider?.name ?? 'ยังไม่มี'}
                </p>
                <p class="mt-1 truncate text-[11px] text-muted/80">OpenAI · Anthropic · Gemini · Ollama</p>
            </a>

            <a
                href="/settings?tab=agent"
                class="group rounded-2xl border border-border bg-surface p-4 transition-colors hover:border-accent/40"
            >
                <div class="flex items-center justify-between">
                    <div class="flex items-center gap-2 text-sm font-semibold text-fg">
                        <Bot class="size-4 text-accent" />
                        Agent
                    </div>
                    <ArrowRight class="size-4 text-muted transition-transform group-hover:translate-x-0.5" />
                </div>
                <p class="mt-2 text-xs text-muted">
                    {agents.length} agent · {mainAgent?.model ?? 'ยังไม่มีโมเดล'}
                </p>
                <p class="mt-1 truncate text-[11px] text-muted/80">{mainAgent?.name ?? 'ยังไม่มี agent'}</p>
            </a>

            <a
                href="/settings?tab=prompts"
                class="group rounded-2xl border border-border bg-surface p-4 transition-colors hover:border-accent/40"
            >
                <div class="flex items-center justify-between">
                    <div class="flex items-center gap-2 text-sm font-semibold text-fg">
                        <Sparkles class="size-4 text-accent" />
                        Prompts
                    </div>
                    <ArrowRight class="size-4 text-muted transition-transform group-hover:translate-x-0.5" />
                </div>
                <p class="mt-2 text-xs text-muted">{prompts} prompt definition{prompts === 1 ? '' : 's'}</p>
                <p class="mt-1 text-[11px] text-muted/80">เพิ่มกฎและวิธีทำงานถาวรให้ Agent</p>
            </a>

            <a
                href="/settings?tab=tools"
                class="group rounded-2xl border border-border bg-surface p-4 transition-colors hover:border-accent/40"
            >
                <div class="flex items-center justify-between">
                    <div class="flex items-center gap-2 text-sm font-semibold text-fg">
                        <Wrench class="size-4 text-accent" />
                        Tools
                    </div>
                    <ArrowRight class="size-4 text-muted transition-transform group-hover:translate-x-0.5" />
                </div>
                <p class="mt-2 text-xs text-muted">{tools} tool definition{tools === 1 ? '' : 's'}</p>
                <p class="mt-1 text-[11px] text-muted/80">Built-in และ Webhook tools ที่ Agent เรียกใช้</p>
            </a>
        </section>

        <section class="flex flex-col gap-3">
            <div class="flex items-center justify-between">
                <div class="flex items-center gap-2 text-sm font-semibold text-fg">
                    <MessageSquare class="size-4 text-muted" />
                    <span>แชทล่าสุด</span>
                </div>
                {#if chats.length > 0}
                    <a href="/chat" class="text-xs font-medium text-accent hover:underline">ดูทั้งหมด</a>
                {/if}
            </div>

            {#if chats.length === 0}
                <div class="rounded-2xl border border-dashed border-border p-8 text-center text-xs text-muted">
                    ยังไม่มีประวัติแชท — เริ่ม conversations แรกของคุณได้จากปุ่มด้านบน
                </div>
            {:else}
                <div class="grid gap-2 sm:grid-cols-2">
                    {#each chats.slice(0, 6) as chat (chat.id)}
                        <a
                            href={`/chat/${chat.id}`}
                            class="group flex items-center gap-3 rounded-xl border border-border bg-surface px-4 py-3 transition-colors hover:border-accent/40 hover:bg-surface-2/50"
                        >
                            <MessageSquare class="size-4 shrink-0 text-muted" />
                            <div class="min-w-0 flex-1">
                                <p class="truncate text-sm font-medium text-fg">{chat.title}</p>
                                <p class="mt-0.5 text-[11px] text-muted">
                                    {chat.agent_id ? 'Agent selected' : 'ค่าเริ่มต้น'} · {new Date(chat.updated_at).toLocaleDateString('th-TH', { dateStyle: 'medium' })}
                                </p>
                            </div>
                            <ArrowRight class="size-3.5 shrink-0 text-muted opacity-0 transition-opacity group-hover:opacity-100" />
                        </a>
                    {/each}
                </div>
            {/if}
        </section>
    </div>
</div>
