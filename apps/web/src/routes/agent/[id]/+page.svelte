<script lang="ts">
    import { page } from '$app/state';
    import { ArrowLeft, Save } from '@lucide/svelte';
    import Button from '#lib/components/ui/Button.svelte';
    import Combobox from '#lib/components/ui/Combobox.svelte';
    import Input from '#lib/components/ui/Input.svelte';
    import Switch from '#lib/components/ui/Switch.svelte';
    import Tabs from '#lib/components/ui/Tabs.svelte';
    import Textarea from '#lib/components/ui/Textarea.svelte';
    import { providerKindLabel } from '#lib/providers.ts';
    import { getAgent, saveAgent } from '#lib/remote/agents.remote.ts';
    import { getProviderModels, getProviders } from '#lib/remote/providers.remote.ts';
    import { getSkills } from '#lib/remote/skills.remote.ts';
    import { toast } from '#lib/stores/toast.svelte.ts';

    const agentId = $derived(page.params.id ?? '');
    const agent = $derived(await getAgent(agentId));
    const allSkills = $derived(await getSkills());
    const providers = $derived(await getProviders());

    let activeTab = $state('general');
    let name = $state('');
    let description = $state('');
    let instructions = $state('');
    let providerId = $state('');
    let model = $state('');
    let temperature = $state(0.7);
    let maxSteps = $state(10);
    let skillIds = $state<string[]>([]);
    let saving = $state(false);

    $effect(() => {
        if (!agent) return;
        name = agent.name;
        description = agent.description;
        instructions = agent.instructions;
        providerId = agent.provider_id ?? providers.find((p) => p.isDefault)?.id ?? providers[0]?.id ?? '';
        model = agent.model;
        temperature = agent.temperature;
        maxSteps = agent.max_steps;
        skillIds = [...agent.skillIds];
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

    function toggleSkillId(id: string, checked: boolean) {
        if (checked) {
            if (!skillIds.includes(id)) skillIds = [...skillIds, id];
        } else {
            skillIds = skillIds.filter((s) => s !== id);
        }
    }

    async function handleSave(e: SubmitEvent) {
        e.preventDefault();
        if (!agent) return;
        saving = true;
        try {
            await saveAgent({
                id: agent.id,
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
        } catch (err) {
            toast.error(err instanceof Error ? err.message : 'บันทึกไม่สำเร็จ');
        } finally {
            saving = false;
        }
    }
</script>

<div class="mx-auto flex max-w-3xl flex-col gap-6 p-6 md:p-8">
    <a href="/agent" class="inline-flex items-center gap-1.5 text-xs text-muted hover:text-fg">
        <ArrowLeft class="size-3.5" />
        <span>กลับไปหน้า Agents</span>
    </a>

    {#if !agent}
        <div class="rounded-2xl border border-border bg-surface p-8 text-center text-sm text-muted">
            ไม่พบ Agent นี้
        </div>
    {:else}
        <div class="flex flex-wrap items-center justify-between gap-3">
            <h1 class="text-xl font-bold text-fg">{agent.name}</h1>
            <Tabs
                bind:value={activeTab}
                items={[
                    { id: 'general', label: 'General & Model' },
                    { id: 'instructions', label: 'Instructions' },
                    { id: 'skills', label: `Skills (${skillIds.length})` }
                ]}
            />
        </div>

        <form onsubmit={handleSave} class="flex flex-col gap-5 rounded-2xl border border-border bg-surface p-5">
            {#if activeTab === 'general'}
                <Input label="ชื่อ Agent" bind:value={name} required />
                <Input label="คำอธิบาย" bind:value={description} />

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
                            <Combobox items={modelItems} bind:value={model} />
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
                        label="Max Steps (ToolLoopAgent)"
                        type="number"
                        min="1"
                        max="30"
                        bind:value={maxSteps}
                    />
                </div>
            {:else if activeTab === 'instructions'}
                <Textarea
                    label="System Instructions"
                    bind:value={instructions}
                    rows={10}
                    required
                />
            {:else}
                <div class="flex flex-col gap-3">
                    {#each allSkills as skill (skill.id)}
                        <div class="flex items-center justify-between rounded-xl border border-border bg-bg px-4 py-3">
                            <div class="min-w-0 pr-4">
                                <div class="text-sm font-medium text-fg">{skill.name}</div>
                                <div class="text-xs text-muted">{skill.description}</div>
                            </div>
                            <Switch
                                checked={skillIds.includes(skill.id)}
                                onchange={(checked) => toggleSkillId(skill.id, checked)}
                            />
                        </div>
                    {/each}
                </div>
            {/if}

            <div class="flex justify-end border-t border-border pt-4">
                <Button type="submit" loading={saving}>
                    <Save class="size-4" />
                    <span>บันทึกการเปลี่ยนแปลง</span>
                </Button>
            </div>
        </form>
    {/if}
</div>
