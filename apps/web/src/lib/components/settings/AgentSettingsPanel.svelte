<script lang="ts">
    import { Bot, Save, Settings2 } from '@lucide/svelte';
    import Badge from '#lib/components/ui/Badge.svelte';
    import Button from '#lib/components/ui/Button.svelte';
    import Combobox from '#lib/components/ui/Combobox.svelte';
    import Input from '#lib/components/ui/Input.svelte';
    import Switch from '#lib/components/ui/Switch.svelte';
    import Textarea from '#lib/components/ui/Textarea.svelte';
    import { providerKindLabel } from '#lib/providers.ts';
    import { getAgents, saveAgent } from '#lib/remote/agents.remote.ts';
    import { getProviderModels, getProviders } from '#lib/remote/providers.remote.ts';
    import { getSkills } from '#lib/remote/skills.remote.ts';
    import { toast } from '#lib/stores/toast.svelte.ts';

    const agents = $derived(await getAgents());
    const allSkills = $derived(await getSkills());
    const providers = $derived(await getProviders());

    let selectedId = $state('');
    let name = $state('');
    let description = $state('');
    let instructions = $state('');
    let providerId = $state('');
    let model = $state('');
    let temperature = $state(0.7);
    let maxSteps = $state(10);
    let skillIds = $state<string[]>([]);
    let saving = $state(false);

    const selected = $derived(agents.find((agent) => agent.id === selectedId) ?? null);
    const promptSkills = $derived(allSkills.filter((skill) => skill.kind === 'prompt'));
    const toolSkills = $derived(allSkills.filter((skill) => skill.kind !== 'prompt'));

    $effect(() => {
        if (!selectedId && agents.length > 0) {
            selectedId = agents[0].id;
        }
    });

    $effect(() => {
        if (!selected) return;
        name = selected.name;
        description = selected.description;
        instructions = selected.instructions;
        providerId = selected.provider_id ?? providers.find((p) => p.isDefault)?.id ?? providers[0]?.id ?? '';
        model = selected.model;
        temperature = selected.temperature;
        maxSteps = selected.max_steps;
        skillIds = [...selected.skillIds];
    });

    const providerModels = $derived(await getProviderModels(providerId || ''));

    const modelItems = $derived(
        [...new Set([...(model ? [model] : []), ...providerModels.models.map((m) => m.id)])].map((item) => ({
            value: item,
            label: item
        }))
    );

    const providerItems = $derived(
        providers.map((provider) => ({
            value: provider.id,
            label: provider.name,
            description: providerKindLabel(provider.kind)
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

    const agentItems = $derived(
        agents.map((agent) => ({
            value: agent.id,
            label: agent.name,
            description: agent.model
        }))
    );

    function toggleSkill(id: string, checked: boolean) {
        if (checked) {
            if (!skillIds.includes(id)) skillIds = [...skillIds, id];
        } else {
            skillIds = skillIds.filter((skillId) => skillId !== id);
        }
    }

    async function handleSave(event: SubmitEvent) {
        event.preventDefault();
        if (!selected) return;
        saving = true;
        try {
            await saveAgent({
                id: selected.id,
                name,
                description,
                instructions,
                providerId,
                model,
                temperature: Number(temperature),
                max_steps: Number(maxSteps),
                skillIds
            });
            toast.success('บันทึก Agent เรียบร้อยแล้ว');
        } catch (error) {
            toast.error(error instanceof Error ? error.message : 'บันทึก Agent ไม่สำเร็จ');
        } finally {
            saving = false;
        }
    }
</script>

<div class="flex flex-col gap-5">
    <div class="flex flex-wrap items-start justify-between gap-3">
        <div>
            <h2 class="text-base font-semibold text-fg">Agent</h2>
            <p class="mt-1 text-xs text-muted">
                ตั้งค่าบุคลิก โมเดล และเครื่องมือที่ Agent ได้รับอนุญาตให้ใช้
            </p>
        </div>
        <a href="/agent" class="text-xs font-medium text-accent hover:underline">จัดการ Agents ทั้งหมด</a>
    </div>

    {#if agents.length === 0}
        <div class="rounded-2xl border border-dashed border-border p-8 text-center text-sm text-muted">
            ยังไม่มี Agent — <a href="/agent" class="text-accent hover:underline">สร้าง Agent แรก</a>
        </div>
    {:else}
        <div class="max-w-md">
            <span class="mb-1.5 block text-xs font-medium text-fg">เลือก Agent</span>
            <Combobox items={agentItems} bind:value={selectedId} placeholder="เลือก Agent" />
        </div>

        {#if selected}
            <form onsubmit={handleSave} class="grid gap-5 lg:grid-cols-[minmax(0,1fr)_280px]">
                <div class="flex flex-col gap-4 rounded-2xl border border-border bg-bg p-4">
                    <div class="flex items-center gap-2">
                        <div class="flex size-8 items-center justify-center rounded-lg bg-accent/15 text-accent">
                            <Bot class="size-4" />
                        </div>
                        <div class="min-w-0">
                            <p class="truncate text-sm font-semibold text-fg">{selected.name}</p>
                            <p class="text-[11px] text-muted">ID: {selected.id}</p>
                        </div>
                    </div>

                    <div class="grid gap-4 sm:grid-cols-2">
                        <Input label="ชื่อ Agent" bind:value={name} required />
                        <Input label="คำอธิบายสั้น ๆ" bind:value={description} />
                    </div>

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

                    {#if providerModels.error}
                        <p class="rounded-lg border border-amber-500/30 bg-amber-500/10 px-3 py-2 text-[11px] text-amber-500">
                            โหลดรายชื่อโมเดลไม่ได้: {providerModels.error}
                        </p>
                    {/if}

                    <div class="grid gap-4 sm:grid-cols-2">
                        <Input
                            label="Temperature (0 - 2)"
                            type="number"
                            step="0.1"
                            min="0"
                            max="2"
                            bind:value={temperature}
                        />
                        <Input
                            label="Max Steps"
                            type="number"
                            min="1"
                            max="30"
                            bind:value={maxSteps}
                        />
                    </div>

                    <Textarea
                        label="System Instructions"
                        bind:value={instructions}
                        rows={8}
                        required
                    />

                    <div class="flex justify-end border-t border-border pt-4">
                        <Button type="submit" loading={saving}>
                            <Save class="size-4" />
                            <span>บันทึก Agent</span>
                        </Button>
                    </div>
                </div>

                <aside class="flex flex-col gap-4 rounded-2xl border border-border bg-bg p-4">
                    <div class="flex items-center gap-2">
                        <Settings2 class="size-4 text-accent" />
                        <h3 class="text-sm font-semibold text-fg">Pin skills</h3>
                    </div>
                    <p class="text-[11px] leading-relaxed text-muted">
                        เลือก prompt และ tool ที่ Agent นี้ใช้ได้ แต่ละรายการต้องเปิดใช้งานในแท็บ
                        Prompts / Tools ด้วย
                    </p>

                    {#if promptSkills.length > 0}
                        <div class="flex flex-col gap-1">
                            <span class="text-[11px] font-medium uppercase tracking-wide text-muted">Prompts</span>
                            {#each promptSkills as skill (skill.id)}
                                <div class="flex items-center justify-between gap-2 rounded-lg px-1 py-1.5">
                                    <span class="min-w-0 truncate text-xs text-fg">{skill.name}</span>
                                    <Switch
                                        checked={skillIds.includes(skill.id)}
                                        onchange={(checked) => toggleSkill(skill.id, checked)}
                                    />
                                </div>
                            {/each}
                        </div>
                    {/if}

                    {#if toolSkills.length > 0}
                        <div class="flex flex-col gap-1">
                            <span class="text-[11px] font-medium uppercase tracking-wide text-muted">Tools</span>
                            {#each toolSkills as skill (skill.id)}
                                <div class="flex items-center justify-between gap-2 rounded-lg px-1 py-1.5">
                                    <span class="flex min-w-0 items-center gap-1.5">
                                        <span class="truncate text-xs text-fg">{skill.name}</span>
                                        <Badge variant={skill.kind === 'builtin' ? 'brand' : 'default'}>
                                            {skill.kind}
                                        </Badge>
                                    </span>
                                    <Switch
                                        checked={skillIds.includes(skill.id)}
                                        onchange={(checked) => toggleSkill(skill.id, checked)}
                                    />
                                </div>
                            {/each}
                        </div>
                    {/if}
                </aside>
            </form>
        {/if}
    {/if}
</div>
