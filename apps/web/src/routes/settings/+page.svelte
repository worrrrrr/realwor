<script lang="ts">
    import { RefreshCw, Save } from '@lucide/svelte';
    import Badge from '#lib/components/ui/Badge.svelte';
    import Button from '#lib/components/ui/Button.svelte';
    import Combobox from '#lib/components/ui/Combobox.svelte';
    import Input from '#lib/components/ui/Input.svelte';
    import ThemeSwitcher from '#lib/components/ui/ThemeSwitcher.svelte';
    import { getOllamaModels, getSettings, updateSettings } from '#lib/remote/settings.remote.ts';
    import { toast } from '#lib/stores/toast.svelte.ts';

    const settings = $derived(await getSettings());
    const ollama = $derived(await getOllamaModels());

    let baseUrl = $state('');
    let defaultModel = $state('');
    let saving = $state(false);
    let refreshing = $state(false);

    $effect(() => {
        baseUrl = settings.ollamaBaseUrl;
        defaultModel = settings.defaultModel;
    });

    const modelItems = $derived(
        ollama.models.map((m) => ({
            value: m.name,
            label: m.name,
            description: m.size ? `${(m.size / 1e9).toFixed(1)} GB` : undefined
        }))
    );

    async function handleSave(e: SubmitEvent) {
        e.preventDefault();
        saving = true;
        try {
            await updateSettings({ ollamaBaseUrl: baseUrl, defaultModel });
            toast.success('บันทึกการตั้งค่าเรียบร้อยแล้ว');
        } catch (err) {
            toast.error(err instanceof Error ? err.message : 'บันทึกไม่สำเร็จ');
        } finally {
            saving = false;
        }
    }

    async function handleRefreshModels() {
        refreshing = true;
        try {
            await getOllamaModels().refresh();
        } finally {
            refreshing = false;
        }
    }
</script>

<div class="mx-auto flex max-w-3xl flex-col gap-6 p-6 md:p-8">
    <div class="flex items-center justify-between">
        <div>
            <h1 class="text-xl font-bold text-fg">Settings</h1>
            <p class="text-xs text-muted">ตั้งค่า Ollama Server, โมเดลเริ่มต้น และธีมของแอป</p>
        </div>
        <Badge variant={ollama.connected ? 'success' : 'danger'}>
            {ollama.connected ? `เชื่อมต่อแล้ว (${ollama.models.length} โมเดล)` : 'ไม่พบ Ollama'}
        </Badge>
    </div>

    <form onsubmit={handleSave} class="flex flex-col gap-5 rounded-2xl border border-border bg-surface p-5">
        <Input
            label="Ollama Base URL"
            bind:value={baseUrl}
            placeholder="http://127.0.0.1:11434"
            required
        />

        <div class="flex flex-col gap-1.5">
            <div class="flex items-center justify-between">
                <span class="text-xs font-medium text-fg">Default Model</span>
                <button
                    type="button"
                    onclick={handleRefreshModels}
                    class="inline-flex items-center gap-1 text-xs text-accent hover:underline cursor-pointer"
                >
                    <RefreshCw class="size-3 {refreshing ? 'animate-spin' : ''}" />
                    <span>ดึงรายชื่อโมเดล</span>
                </button>
            </div>

            {#if modelItems.length > 0}
                <Combobox
                    items={modelItems}
                    bind:value={defaultModel}
                    placeholder="เลือกโมเดลจาก Ollama"
                />
            {:else}
                <Input bind:value={defaultModel} placeholder="เช่น qwen2.5, llama3.2" />
            {/if}
        </div>

        {#if ollama.error}
            <p class="rounded-lg border border-red-500/30 bg-red-500/10 px-3 py-2 text-xs text-red-500">
                {ollama.error}
            </p>
        {/if}

        <div class="flex justify-end">
            <Button type="submit" loading={saving}>
                <Save class="size-4" />
                <span>บันทึกการตั้งค่า</span>
            </Button>
        </div>
    </form>

    <div class="rounded-2xl border border-border bg-surface p-5">
        <ThemeSwitcher />
    </div>
</div>