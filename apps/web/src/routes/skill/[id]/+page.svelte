<script lang="ts">
    import { page } from '$app/state';
    import { ArrowLeft, Save } from '@lucide/svelte';
    import Button from '#lib/components/ui/Button.svelte';
    import Input from '#lib/components/ui/Input.svelte';
    import Switch from '#lib/components/ui/Switch.svelte';
    import Textarea from '#lib/components/ui/Textarea.svelte';
    import { getSkill, saveSkill } from '#lib/remote/skills.remote';
    import { toast } from '#lib/stores/toast.svelte';

    const skillId = $derived(page.params.id ?? '');
    const skill = $derived(await getSkill(skillId));

    let name = $state('');
    let description = $state('');
    let config = $state('{}');
    let enabled = $state(true);
    let saving = $state(false);

    $effect(() => {
        if (!skill) return;
        name = skill.name;
        description = skill.description;
        config = skill.config;
        enabled = skill.enabled === 1;
    });

    async function handleSave(e: SubmitEvent) {
        e.preventDefault();
        if (!skill) return;
        saving = true;
        try {
            await saveSkill({
                id: skill.id,
                name,
                description,
                kind: skill.kind,
                config,
                enabled
            });
            toast.success('บันทึก Skill เรียบร้อย');
        } catch (err) {
            toast.error(err instanceof Error ? err.message : 'บันทึกไม่สำเร็จ');
        } finally {
            saving = false;
        }
    }
</script>

<div class="mx-auto flex max-w-2xl flex-col gap-6 p-6 md:p-8">
    <a href="/skill" class="inline-flex items-center gap-1.5 text-xs text-zinc-400 hover:text-zinc-100">
        <ArrowLeft class="size-3.5" />
        <span>กลับไปหน้า Skills</span>
    </a>

    {#if !skill}
        <div class="rounded-2xl border border-zinc-800 bg-zinc-900/50 p-8 text-center text-sm text-zinc-400">
            ไม่พบ Skill นี้
        </div>
    {:else}
        <form onsubmit={handleSave} class="flex flex-col gap-5 rounded-2xl border border-zinc-800 bg-zinc-900/60 p-5">
            <div class="flex items-center justify-between">
                <h1 class="text-lg font-bold text-zinc-100">แก้ไข Skill</h1>
                <Switch bind:checked={enabled} label={enabled ? 'เปิดใช้งาน' : 'ปิด'} />
            </div>

            <Input label="ชื่อ Skill" bind:value={name} required />
            <Input label="คำอธิบาย" bind:value={description} required />
            <Textarea label="Config (JSON)" bind:value={config} rows={6} class="font-mono text-xs" />

            <div class="flex justify-end">
                <Button type="submit" loading={saving}>
                    <Save class="size-4" />
                    <span>บันทึก</span>
                </Button>
            </div>
        </form>
    {/if}
</div>