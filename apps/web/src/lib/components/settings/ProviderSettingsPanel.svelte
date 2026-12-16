<script lang="ts">
    import {
        CircleAlert,
        CircleCheck,
        Cloud,
        KeyRound,
        LoaderCircle,
        Plug,
        Plus,
        RefreshCw,
        Save,
        Server,
        Trash
    } from '@lucide/svelte';
    import Badge from '#lib/components/ui/Badge.svelte';
    import Button from '#lib/components/ui/Button.svelte';
    import Dialog from '#lib/components/ui/Dialog.svelte';
    import Input from '#lib/components/ui/Input.svelte';
    import List from '#lib/components/ui/List.svelte';
    import Switch from '#lib/components/ui/Switch.svelte';
    import {
        PROVIDER_TEMPLATES,
        providerKindLabel,
        providerTone,
        type ProviderKind,
        type ProviderProbeResult,
        type ProviderSummary
    } from '#lib/providers.ts';
    import {
        deleteProvider,
        getProviders,
        saveProvider,
        setDefaultProvider,
        testProvider
    } from '#lib/remote/providers.remote.ts';
    import { toast } from '#lib/stores/toast.svelte.ts';

    const providers = $derived(await getProviders());

    let dialogOpen = $state(false);
    let editingId = $state<string | null>(null);
    let templateId = $state('openai');
    let name = $state('');
    let kind = $state<ProviderKind>('openai');
    let baseUrl = $state('');
    let apiKey = $state('');
    let requiresApiKey = $state(true);
    let enabled = $state(true);
    let showKey = $state(false);
    let saving = $state(false);
    let testing = $state(false);
    let defaultingId = $state<string | null>(null);
    let probe = $state<ProviderProbeResult | null>(null);

    const editing = $derived(editingId ? (providers.find((item) => item.id === editingId) ?? null) : null);
    const hasStoredKey = $derived(Boolean(editing?.hasApiKey));
    const selectedTemplate = $derived(
        PROVIDER_TEMPLATES.find((template) => template.id === templateId) ?? PROVIDER_TEMPLATES[0]
    );

    function applyTemplate(template: (typeof PROVIDER_TEMPLATES)[number]) {
        templateId = template.id;
        name = template.name;
        kind = template.kind;
        baseUrl = template.baseUrl;
        requiresApiKey = template.requiresApiKey;
        apiKey = '';
        enabled = true;
        probe = null;
    }

    function openCreate() {
        editingId = null;
        showKey = false;
        applyTemplate(PROVIDER_TEMPLATES[0]);
        dialogOpen = true;
    }

    function openEdit(id: string) {
        const provider = providers.find((item) => item.id === id);
        if (!provider) return;
        editingId = provider.id;
        templateId =
            PROVIDER_TEMPLATES.find((template) => template.kind === provider.kind)?.id ?? 'custom';
        name = provider.name;
        kind = provider.kind;
        baseUrl = provider.baseUrl;
        requiresApiKey = provider.requiresApiKey;
        enabled = provider.enabled;
        apiKey = '';
        showKey = false;
        probe = null;
        dialogOpen = true;
    }

    async function testConnection() {
        if (!baseUrl.trim()) {
            toast.error('กรุณากรอก Base URL');
            return;
        }
        testing = true;
        probe = null;
        try {
            probe = await testProvider({
                id: editingId ?? undefined,
                kind,
                baseUrl,
                apiKey: apiKey.trim() || undefined,
                requiresApiKey
            });
            if (probe.connected) {
                toast.success(`เชื่อมต่อสำเร็จ · พบ ${probe.models.length} โมเดล`);
            } else {
                toast.error(probe.error ?? 'เชื่อมต่อไม่สำเร็จ');
            }
        } catch (error) {
            probe = {
                connected: false,
                models: [],
                error: error instanceof Error ? error.message : 'เชื่อมต่อไม่สำเร็จ'
            };
            toast.error(probe.error ?? 'เชื่อมต่อไม่สำเร็จ');
        } finally {
            testing = false;
        }
    }

    async function handleSave(event: SubmitEvent) {
        event.preventDefault();
        if (requiresApiKey && !apiKey.trim() && !hasStoredKey) {
            toast.error('Provider นี้ต้องใช้ API key');
            return;
        }
        saving = true;
        try {
            await saveProvider({
                id: editingId ?? undefined,
                name: name.trim(),
                kind,
                baseUrl,
                apiKey: apiKey.trim() || undefined,
                requiresApiKey,
                enabled
            });
            toast.success(editingId ? 'บันทึก Provider แล้ว' : 'เพิ่ม Provider แล้ว');
            dialogOpen = false;
        } catch (error) {
            toast.error(error instanceof Error ? error.message : 'บันทึก Provider ไม่สำเร็จ');
        } finally {
            saving = false;
        }
    }

    async function handleDelete(provider: ProviderSummary) {
        if (!confirm(`ลบ Provider "${provider.name}"?\nAgent ที่ผูกกับ Provider นี้จะถูกย้ายไปใช้ Provider เริ่มต้น`)) {
            return;
        }
        try {
            await deleteProvider(provider.id);
            toast.success('ลบ Provider แล้ว');
        } catch (error) {
            toast.error(error instanceof Error ? error.message : 'ลบ Provider ไม่สำเร็จ');
        }
    }

    async function handleSetDefault(provider: ProviderSummary) {
        defaultingId = provider.id;
        try {
            const result = await setDefaultProvider(provider.id);
            if (result.connected) {
                toast.success(`ตั้ง ${provider.name} เป็นค่าเริ่มต้น · ${result.model}`);
            } else {
                toast.info(`ตั้ง ${provider.name} เป็นค่าเริ่มต้นแล้ว`);
            }
        } catch (error) {
            toast.error(error instanceof Error ? error.message : 'ตั้งค่าเริ่มต้นไม่สำเร็จ');
        } finally {
            defaultingId = null;
        }
    }
</script>

<div class="flex flex-col gap-5">
    <div class="flex flex-wrap items-start justify-between gap-3">
        <div>
            <h2 class="text-base font-semibold text-fg">Providers</h2>
            <p class="mt-1 text-xs text-muted">
                เชื่อมต่อโมเดลจากผู้ให้บริการหลายเจ้า และเลือกเป็นค่าเริ่มต้นหรือผูกกับ Agent
            </p>
        </div>
        <Button size="sm" onclick={openCreate}>
            <Plus class="size-3.5" />
            <span>เพิ่ม Provider</span>
        </Button>
    </div>

    <List items={providers} key={(provider) => provider.id}>
        {#snippet item(provider)}
            <div class="rounded-2xl border border-border bg-bg p-4 transition-colors hover:border-accent/25">
                <div class="flex flex-wrap items-start justify-between gap-3">
                    <div class="flex min-w-0 items-start gap-3">
                        <div
                            class="flex size-10 shrink-0 items-center justify-center rounded-xl {providerTone(
                                provider.kind
                            )}"
                        >
                            {#if provider.kind === 'ollama'}
                                <Server class="size-4.5" />
                            {:else if provider.kind === 'openai-compatible'}
                                <Plug class="size-4.5" />
                            {:else}
                                <Cloud class="size-4.5" />
                            {/if}
                        </div>
                        <div class="min-w-0">
                            <div class="flex flex-wrap items-center gap-2">
                                <h3 class="text-sm font-semibold text-fg">{provider.name}</h3>
                                {#if provider.isDefault}
                                    <Badge variant="brand">ค่าเริ่มต้น</Badge>
                                {/if}
                                {#if !provider.enabled}
                                    <Badge variant="default">ปิดใช้งาน</Badge>
                                {/if}
                            </div>
                            <p class="mt-1 text-xs text-muted">
                                {providerKindLabel(provider.kind)} ·
                                <span class="font-mono text-[11px]">{provider.baseUrl}</span>
                            </p>
                            <div class="mt-2 flex flex-wrap items-center gap-1.5">
                                {#if provider.requiresApiKey}
                                    <Badge variant={provider.hasApiKey ? 'success' : 'danger'}>
                                        {#if provider.hasApiKey}
                                            <KeyRound class="size-3" />
                                            API key {provider.apiKeyHint ?? 'บันทึกแล้ว'}
                                        {:else}
                                            ยังไม่มี API key
                                        {/if}
                                    </Badge>
                                {:else}
                                    <Badge variant="default">
                                        <KeyRound class="size-3" />
                                        ไม่ต้องใช้ API key
                                    </Badge>
                                {/if}
                            </div>
                        </div>
                    </div>

                    <div class="flex flex-wrap items-center gap-1">
                        {#if !provider.isDefault}
                            <Button
                                size="sm"
                                variant="ghost"
                                loading={defaultingId === provider.id}
                                onclick={() => handleSetDefault(provider)}
                            >
                                ตั้งเป็นค่าเริ่มต้น
                            </Button>
                        {/if}
                        <Button size="sm" variant="ghost" onclick={() => openEdit(provider.id)}>แก้ไข</Button>
                        <button
                            type="button"
                            disabled={providers.length <= 1}
                            onclick={() => handleDelete(provider)}
                            aria-label={`ลบ ${provider.name}`}
                            title={providers.length <= 1 ? 'ต้องมี Provider อย่างน้อย 1 รายการ' : 'ลบ Provider'}
                            class="rounded-lg p-1.5 text-muted hover:bg-surface-2 hover:text-red-400 disabled:cursor-not-allowed disabled:opacity-30"
                        >
                            <Trash class="size-3.5" />
                        </button>
                    </div>
                </div>
            </div>
        {/snippet}
        {#snippet empty()}
            <div class="rounded-2xl border border-dashed border-border p-8 text-center">
                <p class="text-sm text-fg">ยังไม่มี Provider</p>
                <p class="mt-1 text-xs text-muted">เพิ่ม OpenAI, Anthropic, Gemini, Ollama หรือ endpoint ของคุณเอง</p>
            </div>
        {/snippet}
    </List>
</div>

<Dialog
    bind:open={dialogOpen}
    size="lg"
    title={editingId ? `แก้ไข ${editing?.name ?? 'Provider'}` : 'เพิ่ม Provider'}
    description={editingId
        ? 'อัปเดตชื่อ, endpoint หรือ API key ของ Provider นี้'
        : 'เลือกผู้ให้บริการแล้วกรอกข้อมูลเชื่อมต่อ ระบบจะทดสอบและดึงรายชื่อโมเดลให้'}
>
    <form id="provider-form" onsubmit={handleSave} class="flex flex-col gap-4">
        {#if !editingId}
            <div class="flex flex-col gap-1.5">
                <span class="text-xs font-medium text-fg">เลือกผู้ให้บริการ</span>
                <div class="grid gap-2 sm:grid-cols-2">
                    {#each PROVIDER_TEMPLATES as template (template.id)}
                        <button
                            type="button"
                            onclick={() => applyTemplate(template)}
                            class="flex flex-col items-start gap-1 rounded-xl border p-3 text-left transition-colors {templateId ===
                            template.id
                                ? 'border-accent bg-accent/5 ring-1 ring-accent'
                                : 'border-border hover:border-muted/50 hover:bg-surface-2/50'}"
                        >
                            <span class="flex items-center gap-2">
                                <span
                                    class="flex size-7 items-center justify-center rounded-lg {providerTone(template.kind)}"
                                >
                                    {#if template.kind === 'ollama'}
                                        <Server class="size-3.5" />
                                    {:else if template.kind === 'openai-compatible'}
                                        <Plug class="size-3.5" />
                                    {:else}
                                        <Cloud class="size-3.5" />
                                    {/if}
                                </span>
                                <span class="text-xs font-semibold text-fg">{template.name}</span>
                            </span>
                            <span class="text-[11px] leading-snug text-muted">{template.description}</span>
                        </button>
                    {/each}
                </div>
            </div>
        {:else}
            <div class="flex items-center gap-2">
                <Badge variant="brand">{providerKindLabel(kind)}</Badge>
                {#if editing?.isDefault}
                    <Badge variant="success">ค่าเริ่มต้น</Badge>
                {/if}
            </div>
        {/if}

        <div class="grid gap-4 sm:grid-cols-2">
            <Input label="ชื่อที่แสดง" bind:value={name} placeholder="เช่น OpenAI Production" required />
            <Input
                label="Base URL"
                bind:value={baseUrl}
                placeholder={selectedTemplate.baseUrl || 'https://api.example.com/v1'}
                required
            />
        </div>

        <div class="flex flex-col gap-1.5">
            <div class="flex items-center justify-between">
                <label for="provider-api-key" class="text-xs font-medium text-fg">
                    API Key {requiresApiKey ? '' : '(ไม่บังคับ)'}
                </label>
                {#if apiKey}
                    <button
                        type="button"
                        onclick={() => (showKey = !showKey)}
                        class="text-[11px] font-medium text-muted hover:text-fg"
                    >
                        {showKey ? 'ซ่อน' : 'แสดง'}
                    </button>
                {/if}
            </div>
            <Input
                id="provider-api-key"
                bind:value={apiKey}
                type={showKey ? 'text' : 'password'}
                placeholder={hasStoredKey ? 'มีคีย์บันทึกไว้แล้ว — เว้นว่างเพื่อใช้คีย์เดิม' : 'sk-...'}
                autocomplete="off"
            />
            <p class="text-[11px] leading-relaxed text-muted">
                {#if hasStoredKey}
                    API key ถูกเก็บไว้ในเครื่องแล้ว ระบบไม่ส่งคีย์กลับมายัง browser
                {:else}
                    คีย์ถูกเก็บใน SQLite บนเครื่องนี้เท่านั้น และไม่ถูกส่งกลับมายัง browser
                {/if}
            </p>
        </div>

        <div class="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border bg-bg px-3 py-2.5">
            <Switch bind:checked={enabled} label={enabled ? 'เปิดใช้งาน' : 'ปิดใช้งาน'} />
            <Button type="button" variant="secondary" size="sm" loading={testing} onclick={testConnection}>
                {#if !testing}
                    <RefreshCw class="size-3.5" />
                {:else}
                    <LoaderCircle class="size-3.5 animate-spin" />
                {/if}
                <span>ทดสอบการเชื่อมต่อ</span>
            </Button>
        </div>

        {#if probe}
            {#if probe.connected}
                <div class="rounded-xl border border-emerald-500/25 bg-emerald-500/5 p-3">
                    <div class="flex items-center gap-2 text-xs font-medium text-emerald-500">
                        <CircleCheck class="size-4" />
                        <span>เชื่อมต่อสำเร็จ · พบ {probe.models.length} โมเดล</span>
                    </div>
                    {#if probe.models.length > 0}
                        <div class="mt-2 flex flex-wrap gap-1.5">
                            {#each probe.models.slice(0, 8) as model (model.id)}
                                <Badge variant="default">{model.name}</Badge>
                            {/each}
                            {#if probe.models.length > 8}
                                <Badge variant="default">+{probe.models.length - 8}</Badge>
                            {/if}
                        </div>
                    {/if}
                </div>
            {:else}
                <div class="flex items-start gap-2 rounded-xl border border-red-500/25 bg-red-500/5 p-3 text-xs text-red-500">
                    <CircleAlert class="mt-0.5 size-4 shrink-0" />
                    <p class="min-w-0 break-words">{probe.error ?? 'เชื่อมต่อไม่สำเร็จ'}</p>
                </div>
            {/if}
        {/if}
    </form>

    {#snippet footer()}
        <Button variant="ghost" onclick={() => (dialogOpen = false)}>ยกเลิก</Button>
        <Button type="submit" form="provider-form" loading={saving}>
            <Save class="size-4" />
            <span>{editingId ? 'บันทึก Provider' : 'เพิ่ม Provider'}</span>
        </Button>
    {/snippet}
</Dialog>
