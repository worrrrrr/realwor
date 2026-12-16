<script lang="ts">
    import { page } from '$app/state';
    import { RefreshCw, Save } from '@lucide/svelte';
    import Badge from '#lib/components/ui/Badge.svelte';
    import Button from '#lib/components/ui/Button.svelte';
    import Card from '#lib/components/ui/Card.svelte';
    import Combobox from '#lib/components/ui/Combobox.svelte';
    import Input from '#lib/components/ui/Input.svelte';
    import Tabs from '#lib/components/ui/Tabs.svelte';
    import ThemeSwitcher from '#lib/components/ui/ThemeSwitcher.svelte';
    import AgentSettingsPanel from '#lib/components/settings/AgentSettingsPanel.svelte';
    import PromptSettingsPanel from '#lib/components/settings/PromptSettingsPanel.svelte';
    import ProviderSettingsPanel from '#lib/components/settings/ProviderSettingsPanel.svelte';
    import ToolSettingsPanel from '#lib/components/settings/ToolSettingsPanel.svelte';
    import { providerKindLabel } from '#lib/providers.ts';
    import { getProviderModels, getProviders } from '#lib/remote/providers.remote.ts';
    import { getSettings, updateSettings } from '#lib/remote/settings.remote.ts';
    import { toast } from '#lib/stores/toast.svelte.ts';

    const tabs = [
        { id: 'general', label: 'General' },
        { id: 'providers', label: 'Providers' },
        { id: 'agent', label: 'Agent' },
        { id: 'prompts', label: 'Prompts' },
        { id: 'tools', label: 'Tools' }
    ];

    const initialTab = page.url.searchParams.get('tab');
    let activeTab = $state(tabs.some((tab) => tab.id === initialTab) ? (initialTab as string) : 'general');

    const settings = $derived(await getSettings());
    const providers = $derived(await getProviders());

    let defaultProviderId = $state('');
    let defaultModel = $state('');
    let saving = $state(false);
    let refreshing = $state(false);

    $effect(() => {
        defaultProviderId = settings.defaultProviderId || providers[0]?.id || '';
        defaultModel = settings.defaultModel;
    });

    const providerModels = $derived(await getProviderModels(defaultProviderId || ''));
    const defaultProvider = $derived(
        providers.find((provider) => provider.id === defaultProviderId) ?? providers[0] ?? null
    );

    const providerItems = $derived(
        providers.map((provider) => ({
            value: provider.id,
            label: provider.name,
            description: providerKindLabel(provider.kind)
        }))
    );

    const modelItems = $derived(
        [...new Set([...(defaultModel ? [defaultModel] : []), ...providerModels.models.map((model) => model.id)])].map(
            (item) => ({ value: item, label: item })
        )
    );

    $effect(() => {
        if (
            !defaultModel &&
            providerModels.connected &&
            providerModels.providerId === defaultProviderId &&
            providerModels.models.length > 0
        ) {
            defaultModel = providerModels.models[0].id;
        }
    });

    async function handleSave(event: SubmitEvent) {
        event.preventDefault();
        saving = true;
        try {
            await updateSettings({ defaultProviderId, defaultModel });
            toast.success('บันทึกค่าเริ่มต้นเรียบร้อยแล้ว');
        } catch (error) {
            toast.error(error instanceof Error ? error.message : 'บันทึกไม่สำเร็จ');
        } finally {
            saving = false;
        }
    }

    async function handleRefreshModels() {
        refreshing = true;
        try {
            await getProviderModels(defaultProviderId || '').refresh();
        } finally {
            refreshing = false;
        }
    }
</script>

<div class="h-full overflow-y-auto">
    <div class="mx-auto flex w-full max-w-5xl flex-col gap-6 p-6 md:p-8">
        <div class="flex flex-wrap items-start justify-between gap-3">
            <div>
                <h1 class="text-xl font-bold text-fg">Settings</h1>
                <p class="mt-1 text-xs text-muted">
                    จัดการ Provider, Agent, Prompts และ Tools ของ workspace
                </p>
            </div>
            <Badge variant={providers.length > 0 ? 'success' : 'danger'}>
                {#if providers.length === 0}
                    No provider configured
                {:else}
                    {providers.length} provider{providers.length === 1 ? '' : 's'} · {defaultProvider?.name ?? '—'}
                {/if}
            </Badge>
        </div>

        <Tabs items={tabs} bind:value={activeTab} />

        {#if activeTab === 'general'}
            <form onsubmit={handleSave}>
                <Card
                    title="Default model routing"
                    description="เลือก Provider และโมเดลเริ่มต้นสำหรับ Agent ใหม่และแชทที่ยังไม่ได้เลือก Agent"
                >
                    <div class="flex flex-col gap-5">
                        {#if providers.length === 0}
                            <div class="rounded-xl border border-dashed border-border p-6 text-center">
                                <p class="text-sm font-medium text-fg">ยังไม่มี Provider</p>
                                <p class="mt-1 text-xs text-muted">
                                    เพิ่ม Provider อย่างน้อยหนึ่งรายการก่อนเลือกโมเดลเริ่มต้น
                                </p>
                                <Button
                                    class="mt-3"
                                    size="sm"
                                    type="button"
                                    onclick={() => (activeTab = 'providers')}
                                >
                                    ไปที่ Providers
                                </Button>
                            </div>
                        {:else}
                            <div class="grid gap-4 sm:grid-cols-2">
                                <div class="flex flex-col gap-1.5">
                                    <span class="text-xs font-medium text-fg">Provider เริ่มต้น</span>
                                    <Combobox
                                        items={providerItems}
                                        bind:value={defaultProviderId}
                                        onchange={() => (defaultModel = '')}
                                        placeholder="เลือก Provider"
                                    />
                                    {#if defaultProvider}
                                        <p class="text-[11px] text-muted">
                                            {providerKindLabel(defaultProvider.kind)} · {defaultProvider.baseUrl}
                                        </p>
                                    {/if}
                                </div>

                                <div class="flex flex-col gap-1.5">
                                    <div class="flex items-center justify-between">
                                        <span class="text-xs font-medium text-fg">Default Model</span>
                                        <button
                                            type="button"
                                            onclick={handleRefreshModels}
                                            class="inline-flex items-center gap-1 text-xs text-accent hover:underline"
                                        >
                                            <RefreshCw class="size-3 {refreshing ? 'animate-spin' : ''}" />
                                            <span>ดึงรายชื่อโมเดล</span>
                                        </button>
                                    </div>

                                    {#if modelItems.length > 0}
                                        <Combobox
                                            items={modelItems}
                                            bind:value={defaultModel}
                                            placeholder="เลือกโมเดลจาก Provider"
                                        />
                                    {:else}
                                        <Input bind:value={defaultModel} placeholder="เช่น gpt-4o-mini, qwen2.5" />
                                    {/if}
                                </div>
                            </div>

                            {#if providerModels.error}
                                <p class="rounded-lg border border-amber-500/30 bg-amber-500/10 px-3 py-2 text-xs text-amber-500">
                                    โหลดรายชื่อโมเดลไม่ได้: {providerModels.error} — ยังสามารถพิมพ์ชื่อโมเดลเองได้
                                </p>
                            {/if}
                        {/if}

                        <div class="flex justify-end border-t border-border pt-4">
                            <Button type="submit" loading={saving} disabled={providers.length === 0}>
                                <Save class="size-4" />
                                <span>บันทึกค่าเริ่มต้น</span>
                            </Button>
                        </div>
                    </div>
                </Card>
            </form>

            <Card padding="lg">
                <ThemeSwitcher />
            </Card>
        {:else if activeTab === 'providers'}
            <ProviderSettingsPanel />
        {:else if activeTab === 'agent'}
            <AgentSettingsPanel />
        {:else if activeTab === 'prompts'}
            <PromptSettingsPanel />
        {:else}
            <ToolSettingsPanel />
        {/if}
    </div>
</div>
