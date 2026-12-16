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
    const prompts = $derived(skills.filter((skill) => skill.kind === 'prompt'));

    let dialogOpen = $state(false);
    let editingId = $state<string | null>(null);
    let name = $state('');
    let description = $state('');
    let content = $state('');
    let enabled = $state(true);
    let saving = $state(false);

    function promptText(config: string): string {
        try {
            const parsed = JSON.parse(config || '{}');
            return typeof parsed.prompt === 'string' ? parsed.prompt : '';
        } catch {
            return '';
        }
    }

    function openCreate() {
        editingId = null;
        name = '';
        description = '';
        content = '';
        enabled = true;
        dialogOpen = true;
    }

    function openEdit(id: string) {
        const skill = prompts.find((prompt) => prompt.id === id);
        if (!skill) return;
        editingId = skill.id;
        name = skill.name;
        description = skill.description;
        content = promptText(skill.config);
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
                kind: 'prompt',
                config: JSON.stringify({ prompt: content }),
                enabled
            });
            toast.success(editingId ? 'บันทึก Prompt แล้ว' : 'เพิ่ม Prompt แล้ว');
            dialogOpen = false;
        } catch (error) {
            toast.error(error instanceof Error ? error.message : 'บันทึก Prompt ไม่สำเร็จ');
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
        if (!confirm(`ลบ Prompt "${label}"?`)) return;
        try {
            await deleteSkill(id);
            toast.success('ลบ Prompt แล้ว');
        } catch (error) {
            toast.error(error instanceof Error ? error.message : 'ลบ Prompt ไม่สำเร็จ');
        }
    }
</script>

<div class="flex flex-col gap-5">
    <div class="flex flex-wrap items-start justify-between gap-3">
        <div>
            <h2 class="text-base font-semibold text-fg">Prompts</h2>
            <p class="mt-1 text-xs text-muted">
                คำสั่งเพิ่มเติมที่ถูกต่อเข้ากับ System Instructions ของ Agent
            </p>
        </div>
        <Button size="sm" onclick={openCreate}>
            <Plus class="size-3.5" />
            <span>เพิ่ม Prompt</span>
        </Button>
    </div>

    <List items={prompts} key={(prompt) => prompt.id}>
        {#snippet item(prompt)}
            <div class="rounded-2xl border border-border bg-bg p-4">
                <div class="flex flex-wrap items-start justify-between gap-3">
                    <div class="min-w-0">
                        <div class="flex flex-wrap items-center gap-2">
                            <h3 class="text-sm font-semibold text-fg">{prompt.name}</h3>
                            <Badge variant="brand">prompt</Badge>
                            {#if prompt.enabled !== 1}
                                <Badge variant="default">disabled</Badge>
                            {/if}
                        </div>
                        <p class="mt-1 text-xs text-muted">{prompt.description}</p>
                    </div>
                    <div class="flex items-center gap-2">
                        <Switch
                            checked={prompt.enabled === 1}
                            onchange={(checked) => handleToggle(prompt.id, checked)}
                        />
                        <Button size="sm" variant="ghost" onclick={() => openEdit(prompt.id)}>แก้ไข</Button>
                        <button
                            type="button"
                            onclick={() => handleDelete(prompt.id, prompt.name)}
                            aria-label={`ลบ ${prompt.name}`}
                            class="rounded-lg p-1.5 text-muted hover:bg-surface-2 hover:text-red-400"
                        >
                            <Trash class="size-3.5" />
                        </button>
                    </div>
                </div>
                {#if promptText(prompt.config)}
                    <p class="mt-3 line-clamp-2 rounded-lg bg-surface px-3 py-2 text-xs leading-relaxed text-muted">
                        {promptText(prompt.config)}
                    </p>
                {/if}
            </div>
        {/snippet}
        {#snippet empty()}
            <div class="rounded-2xl border border-dashed border-border p-8 text-center">
                <p class="text-sm text-fg">ยังไม่มี Prompt</p>
                <p class="mt-1 text-xs text-muted">
                    เพิ่มคำสั่งเช่น “ตอบกระชับ เป็นภาษาไทย” หรือ “ตรวจโค้ดก่อนสรุป”
                </p>
            </div>
        {/snippet}
    </List>
</div>

<Dialog bind:open={dialogOpen} title={editingId ? 'แก้ไข Prompt' : 'เพิ่ม Prompt'}>
    <form id="prompt-form" onsubmit={handleSave} class="flex flex-col gap-4">
        <Input label="ชื่อ Prompt" bind:value={name} placeholder="เช่น Reviewer" required />
        <Input
            label="คำอธิบาย (ให้ Agent รู้ว่าเมื่อไรควรใช้)"
            bind:value={description}
            placeholder="ใช้ตรวจสอบโค้ดก่อนสรุป"
            required
        />
        <Textarea label="Prompt" bind:value={content} rows={6} required />
        <Switch bind:checked={enabled} label={enabled ? 'เปิดใช้งาน' : 'ปิดอยู่'} />
    </form>
    {#snippet footer()}
        <Button variant="ghost" onclick={() => (dialogOpen = false)}>ยกเลิก</Button>
        <Button type="submit" form="prompt-form" loading={saving}>
            <Save class="size-4" />
            <span>บันทึก</span>
        </Button>
    {/snippet}
</Dialog>
