<script lang="ts">
    import { goto } from '$app/navigation';
    import { Bot, Plus, Trash } from '@lucide/svelte';
    import Badge from '#lib/components/ui/Badge.svelte';
    import Button from '#lib/components/ui/Button.svelte';
    import Combobox from '#lib/components/ui/Combobox.svelte';
    import Dialog from '#lib/components/ui/Dialog.svelte';
    import Input from '#lib/components/ui/Input.svelte';
    import Textarea from '#lib/components/ui/Textarea.svelte';
    import { deleteAgent, getAgents, saveAgent } from '#lib/remote/agents.remote.ts';
    import { getProviderModels, getProviders } from '#lib/remote/providers.remote.ts';
    import { getSettings } from '#lib/remote/settings.remote.ts';
    import { toast } from '#lib/stores/toast.svelte.ts';

    const agents = $derived(await getAgents());
    const settings = $derived(await getSettings());
    const providers = $derived(await getProviders());

    let openCreate = $state(false);
    let name = $state('');
    let description = $state('');
    let instructions = $state('You are a helpful AI assistant.');
    let providerId = $state('');
    let model = $state('');
    let saving = $state(false);

    $effect(() => {
        if (!providerId) {
            providerId = settings.defaultProviderId || providers[0]?.id || '';
            if (!model) model = settings.defaultModel;
        }
    });

    const providerModels = $derived(await getProviderModels(providerId || ''));
    const providerItems = $derived(
        providers.map((provider) => ({ value: provider.id, label: provider.name }))
    );
    const modelItems = $derived(
        [...new Set([...(model ? [model] : []), ...providerModels.models.map((m) => m.id)])].map((item) => ({
            value: item,
            label: item
        }))
    );

    $effect(() => {
        if (
            !model &&
            providerModels.connected &&
            providerModels.providerId === providerId &&
            providerModels.models.length > 0
        ) {
            model = providerModels.models[0].id;
        }
    });

    async function handleCreate(e: SubmitEvent) {
        e.preventDefault();
        saving = true;
        try {
            const res = await saveAgent({
                name,
                description,
                instructions,
                providerId,
                model: model || settings.defaultModel,
                temperature: 0.7,
                max_steps: 10,
                skillIds: []
            });
            openCreate = false;
            name = '';
            description = '';
            toast.success('สร้าง Agent แล้ว');
            await goto(`/agent/${res.id}`);
        } catch (err) {
            toast.error(err instanceof Error ? err.message : 'สร้าง Agent ไม่สำเร็จ');
        } finally {
            saving = false;
        }
    }
</script>

<div class="mx-auto flex max-w-4xl flex-col gap-6 p-6 md:p-8">
    <div class="flex items-center justify-between">
        <div>
            <h1 class="text-xl font-bold text-fg">AI Agents</h1>
            <p class="text-xs text-muted">จัดการโปรไฟล์ AI Agent และสิทธิ์การใช้ Tools</p>
        </div>
        <Button onclick={() => (openCreate = true)}>
            <Plus class="size-4" />
            <span>สร้าง Agent</span>
        </Button>
    </div>

    <div class="grid gap-3 sm:grid-cols-2">
        {#each agents as agent (agent.id)}
            <div class="flex flex-col justify-between gap-4 rounded-2xl border border-border bg-surface p-4">
                <a href="/agent/{agent.id}" class="group flex flex-col gap-1.5">
                    <div class="flex items-center justify-between gap-2">
                        <span class="flex items-center gap-2 font-semibold text-fg group-hover:text-accent">
                            <Bot class="size-4 text-accent" />
                            {agent.name}
                        </span>
                        <Badge variant="brand">{agent.model}</Badge>
                    </div>
                    <p class="line-clamp-2 text-xs text-muted">
                        {agent.description || agent.instructions}
                    </p>
                </a>

                <div class="flex items-center justify-between border-t border-border pt-3 text-xs text-muted">
                    <span>{agent.skillIds.length} skills · max {agent.max_steps} steps</span>
                    {#if agents.length > 1}
                        <button
                            type="button"
                            onclick={() => deleteAgent(agent.id)}
                            class="rounded p-1 text-muted hover:bg-surface-2 hover:text-red-400 cursor-pointer"
                            aria-label="ลบ Agent"
                        >
                            <Trash class="size-4" />
                        </button>
                    {/if}
                </div>
            </div>
        {/each}
    </div>
</div>

<Dialog bind:open={openCreate} title="สร้าง AI Agent ใหม่">
    <form id="create-agent-form" onsubmit={handleCreate} class="flex flex-col gap-4">
        <Input label="ชื่อ Agent" bind:value={name} placeholder="เช่น Senior Reviewer" required />
        <Input label="คำอธิบายสั้นๆ" bind:value={description} placeholder="หน้าที่หลักของ Agent นี้" />
        <div class="grid gap-4 sm:grid-cols-2">
            <div class="flex flex-col gap-1.5">
                <span class="text-xs font-medium text-fg">Provider</span>
                <Combobox
                    items={providerItems}
                    bind:value={providerId}
                    onchange={() => (model = '')}
                    placeholder="เลือก Provider"
                />
            </div>
            <div class="flex flex-col gap-1.5">
                <span class="text-xs font-medium text-fg">Model</span>
                {#if modelItems.length > 0}
                    <Combobox items={modelItems} bind:value={model} placeholder="เลือกโมเดล" />
                {:else}
                    <Input bind:value={model} placeholder="เช่น gpt-4o-mini, qwen2.5" required />
                {/if}
            </div>
        </div>
        <Textarea label="System Instructions" bind:value={instructions} rows={4} required />
    </form>

    {#snippet footer()}
        <Button variant="ghost" onclick={() => (openCreate = false)}>ยกเลิก</Button>
        <Button type="submit" form="create-agent-form" loading={saving}>สร้าง</Button>
    {/snippet}
</Dialog>
