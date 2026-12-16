<script lang="ts">
    import { Plus, Save, Trash } from '@lucide/svelte';
    import Badge from '#lib/components/ui/Badge.svelte';
    import Button from '#lib/components/ui/Button.svelte';
    import Dialog from '#lib/components/ui/Dialog.svelte';
    import Input from '#lib/components/ui/Input.svelte';
    import List from '#lib/components/ui/List.svelte';
    import Switch from '#lib/components/ui/Switch.svelte';
    import Textarea from '#lib/components/ui/Textarea.svelte';
    import { deleteSkill, getSkills, saveSkill, toggleSkill } from '#lib/remote/skills.remote.ts';
    import { toast } from '#lib/stores/toast.svelte.ts';

    const skills = $derived(await getSkills());
    const tools = $derived(skills.filter((skill) => skill.kind !== 'prompt'));

    let dialogOpen = $state(false);
    let editingId = $state<string | null>(null);
    let name = $state('');
    let description = $state('');
    let url = $state('');
    let method = $state('POST');
    let enabled = $state(true);
    let saving = $state(false);

    function toolConfig(config: string): { url?: string; method?: string; tool?: string } {
        try {
            return JSON.parse(config || '{}');
        } catch {
            return {};
        }
    }

    function openCreate() {
        editingId = null;
        name = '';
        description = '';
        url = '';
        method = 'POST';
        enabled = true;
        dialogOpen = true;
    }

    function openEdit(id: string) {
        const skill = tools.find((tool) => tool.id === id);
        if (!skill || skill.kind !== 'webhook') return;
        const config = toolConfig(skill.config);
        editingId = skill.id;
        name = skill.name;
        description = skill.description;
        url = config.url ?? '';
        method = (config.method ?? 'POST').toUpperCase();
        enabled = skill.enabled === 1;
        dialogOpen = true;
    }

    async function handleSave(event: SubmitEvent) {
        event.preventDefault();
        saving = true;
        try {
            await saveSkill({
                id: editingId ?? undefined,
                name,
                description,
                kind: 'webhook',
                config: JSON.stringify({ url, method }),
                enabled
            });
            toast.success(editingId ? 'บันทึก Tool แล้ว' : 'เพิ่ม Tool แล้ว');
            dialogOpen = false;
        } catch (error) {
            toast.error(error instanceof Error ? error.message : 'บันทึก Tool ไม่สำเร็จ');
        } finally {
            saving = false;
        }
    }

    async function handleToggle(id: string, checked: boolean) {
        try {
            await toggleSkill({ id, enabled: checked });
        } catch (error) {
            toast.error(error instanceof Error ? error.message : 'เปลี่ยนสถานะไม่สำเร็จ');
        }
    }

    async function handleDelete(id: string, label: string) {
        if (!confirm(`ลบ Tool "${label}"?`)) return;
        try {
            await deleteSkill(id);
            toast.success('ลบ Tool แล้ว');
        } catch (error) {
            toast.error(error instanceof Error ? error.message : 'ลบ Tool ไม่สำเร็จ');
        }
    }
</script>

<div class="flex flex-col gap-5">
    <div class="flex flex-wrap items-start justify-between gap-3">
        <div>
            <h2 class="text-base font-semibold text-fg">Tools</h2>
            <p class="mt-1 text-xs text-muted">เครื่องมือที่ Agent เรียกใช้ได้ระหว่างการสนทนา</p>
        </div>
        <Button size="sm" onclick={openCreate}>
            <Plus class="size-3.5" />
            <span>เพิ่ม Tool</span>
        </Button>
    </div>

    <List items={tools} key={(tool) => tool.id}>
        {#snippet item(tool)}
            {@const config = toolConfig(tool.config)}
            <div class="rounded-2xl border border-border bg-bg p-4">
                <div class="flex flex-wrap items-start justify-between gap-3">
                    <div class="min-w-0">
                        <div class="flex flex-wrap items-center gap-2">
                            <h3 class="text-sm font-semibold text-fg">{tool.name}</h3>
                            <Badge variant={tool.kind === 'builtin' ? 'brand' : 'default'}>{tool.kind}</Badge>
                            {#if tool.enabled !== 1}
                                <Badge variant="default">disabled</Badge>
                            {/if}
                        </div>
                        <p class="mt-1 text-xs text-muted">{tool.description}</p>
                        {#if tool.kind === 'builtin'}
                            <p class="mt-2 font-mono text-[11px] text-muted">tool: {config.tool ?? '—'}</p>
                        {:else if config.url}
                            <p class="mt-2 truncate font-mono text-[11px] text-muted">
                                {config.method ?? 'POST'} {config.url}
                            </p>
                        {/if}
                    </div>
                    <div class="flex items-center gap-2">
                        <Switch
                            checked={tool.enabled === 1}
                            onchange={(checked) => handleToggle(tool.id, checked)}
                        />
                        {#if tool.kind === 'webhook'}
                            <Button size="sm" variant="ghost" onclick={() => openEdit(tool.id)}>แก้ไข</Button>
                            <button
                                type="button"
                                onclick={() => handleDelete(tool.id, tool.name)}
                                aria-label={`ลบ ${tool.name}`}
                                class="rounded-lg p-1.5 text-muted hover:bg-surface-2 hover:text-red-400"
                            >
                                <Trash class="size-3.5" />
                            </button>
                        {/if}
                    </div>
                </div>
            </div>
        {/snippet}
        {#snippet empty()}
            <div class="rounded-2xl border border-dashed border-border p-8 text-center text-sm text-muted">
                ยังไม่มี Tool
            </div>
        {/snippet}
    </List>
</div>

<Dialog bind:open={dialogOpen} title={editingId ? 'แก้ไข Tool' : 'เพิ่ม Webhook Tool'}>
    <form id="tool-form" onsubmit={handleSave} class="flex flex-col gap-4">
        <Input label="ชื่อ Tool" bind:value={name} placeholder="เช่น Weather API" required />
        <Input label="คำอธิบาย (ให้ Agent รู้ว่าใช้เมื่อไร)" bind:value={description} required />
        <Input label="Webhook URL" bind:value={url} placeholder="https://..." required />
        <label class="flex flex-col gap-1.5">
            <span class="text-xs font-medium text-fg">Method</span>
            <select
                bind:value={method}
                class="h-9 w-full rounded-lg border border-border bg-bg px-3 text-sm text-fg focus:outline-none focus:ring-2 focus:ring-accent"
            >
                <option value="POST">POST</option>
                <option value="GET">GET</option>
            </select>
        </label>
        <Switch bind:checked={enabled} label={enabled ? 'เปิดใช้งาน' : 'ปิดอยู่'} />
    </form>
    {#snippet footer()}
        <Button variant="ghost" onclick={() => (dialogOpen = false)}>ยกเลิก</Button>
        <Button type="submit" form="tool-form" loading={saving}>
            <Save class="size-4" />
            <span>บันทึก</span>
        </Button>
    {/snippet}
</Dialog>
