<script lang="ts">
    import { goto } from '$app/navigation';
    import { Plus, Trash, Wrench } from '@lucide/svelte';
    import Badge from '#lib/components/ui/Badge.svelte';
    import Button from '#lib/components/ui/Button.svelte';
    import Dialog from '#lib/components/ui/Dialog.svelte';
    import Input from '#lib/components/ui/Input.svelte';
    import Switch from '#lib/components/ui/Switch.svelte';
    import Textarea from '#lib/components/ui/Textarea.svelte';
    import { deleteSkill, getSkills, saveSkill, toggleSkill } from '#lib/remote/skills.remote.ts';
    import { toast } from '#lib/stores/toast.svelte.ts';

    const skills = $derived(await getSkills());

    let openCreate = $state(false);
    let name = $state('');
    let description = $state('');
    let kind = $state<'prompt' | 'webhook'>('prompt');
    let promptOrUrl = $state('');
    let saving = $state(false);

    async function handleCreate(e: SubmitEvent) {
        e.preventDefault();
        saving = true;
        try {
            const config =
                kind === 'webhook'
                    ? JSON.stringify({ url: promptOrUrl, method: 'POST' })
                    : JSON.stringify({ prompt: promptOrUrl });
            const res = await saveSkill({ name, description, kind, config, enabled: true });
            openCreate = false;
            name = '';
            description = '';
            promptOrUrl = '';
            toast.success('สร้าง Skill แล้ว');
            await goto(`/skill/${res.id}`);
        } catch (err) {
            toast.error(err instanceof Error ? err.message : 'สร้าง Skill ไม่สำเร็จ');
        } finally {
            saving = false;
        }
    }
</script>

<div class="mx-auto flex max-w-4xl flex-col gap-6 p-6 md:p-8">
    <div class="flex items-center justify-between">
        <div>
            <h1 class="text-xl font-bold text-fg">Skills & Tools</h1>
            <p class="text-xs text-muted">ความสามารถเสริมที่ Agent เรียกใช้ได้</p>
        </div>
        <Button onclick={() => (openCreate = true)}>
            <Plus class="size-4" />
            <span>สร้าง Skill</span>
        </Button>
    </div>

    <div class="grid gap-3 sm:grid-cols-2">
        {#each skills as skill (skill.id)}
            <div class="flex flex-col justify-between gap-4 rounded-2xl border border-border bg-surface p-4">
                <div class="flex items-start justify-between gap-2">
                    <a href="/skill/{skill.id}" class="min-w-0 flex-1 group">
                        <div class="flex items-center gap-2">
                            <Wrench class="size-4 text-amber-400" />
                            <span class="truncate font-semibold text-fg group-hover:text-accent">
                                {skill.name}
                            </span>
                        </div>
                        <p class="mt-1 line-clamp-2 text-xs text-muted">{skill.description}</p>
                    </a>
                    <Badge variant={skill.kind === 'builtin' ? 'brand' : 'default'}>{skill.kind}</Badge>
                </div>

                <div class="flex items-center justify-between border-t border-border pt-3">
                    <Switch
                        checked={skill.enabled === 1}
                        label={skill.enabled === 1 ? 'เปิดใช้งาน' : 'ปิดอยู่'}
                        onchange={(checked) => toggleSkill({ id: skill.id, enabled: checked })}
                    />
                    {#if skill.kind !== 'builtin'}
                        <button
                            type="button"
                            onclick={() => deleteSkill(skill.id)}
                            class="rounded p-1.5 text-muted hover:bg-surface-2 hover:text-red-400 cursor-pointer"
                            aria-label="ลบ Skill"
                        >
                            <Trash class="size-4" />
                        </button>
                    {/if}
                </div>
            </div>
        {/each}
    </div>
</div>

<Dialog bind:open={openCreate} title="สร้าง Skill ใหม่" description="เพิ่ม Prompt Rule หรือ Webhook Tool">
    <form id="create-skill-form" onsubmit={handleCreate} class="flex flex-col gap-4">
        <Input label="ชื่อ Skill" bind:value={name} placeholder="เช่น Code Reviewer" required />
        <Input label="คำอธิบาย (ให้ Agent อ่าน)" bind:value={description} placeholder="ใช้สำหรับ..." required />

        <div class="flex flex-col gap-1.5">
            <span class="text-xs font-medium text-fg">ประเภท</span>
            <div class="grid grid-cols-2 gap-2">
                <button
                    type="button"
                    onclick={() => (kind = 'prompt')}
                    class="rounded-lg border px-3 py-2 text-xs font-medium cursor-pointer {kind === 'prompt'
                        ? 'border-accent bg-accent/15 text-accent'
                        : 'border-border bg-bg text-muted'}"
                >
                    Prompt Skill
                </button>
                <button
                    type="button"
                    onclick={() => (kind = 'webhook')}
                    class="rounded-lg border px-3 py-2 text-xs font-medium cursor-pointer {kind === 'webhook'
                        ? 'border-accent bg-accent/15 text-accent'
                        : 'border-border bg-bg text-muted'}"
                >
                    Webhook Tool
                </button>
            </div>
        </div>

        {#if kind === 'webhook'}
            <Input label="Webhook URL" bind:value={promptOrUrl} placeholder="https://..." required />
        {:else}
            <Textarea label="คำสั่งเพิ่มเติม (Prompt)" bind:value={promptOrUrl} rows={4} required />
        {/if}
    </form>

    {#snippet footer()}
        <Button variant="ghost" onclick={() => (openCreate = false)}>ยกเลิก</Button>
        <Button type="submit" form="create-skill-form" loading={saving}>บันทึก</Button>
    {/snippet}
</Dialog>