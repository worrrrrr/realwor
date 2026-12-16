<script lang="ts">
    import { goto } from '$app/navigation';
    import { Database, Plus, Trash } from '@lucide/svelte';
    import Button from '#lib/components/ui/Button.svelte';
    import Dialog from '#lib/components/ui/Dialog.svelte';
    import Input from '#lib/components/ui/Input.svelte';
    import Textarea from '#lib/components/ui/Textarea.svelte';
    import { deleteProject, getProjects, saveProject } from '#lib/remote/projects.remote.ts';
    import { toast } from '#lib/stores/toast.svelte.ts';

    const projects = $derived(await getProjects());

    let openCreate = $state(false);
    let name = $state('');
    let description = $state('');
    let context = $state('');
    let saving = $state(false);

    async function handleCreate(e: SubmitEvent) {
        e.preventDefault();
        saving = true;
        try {
            const res = await saveProject({ name, description, context, default_agent_id: null });
            openCreate = false;
            name = '';
            description = '';
            context = '';
            toast.success('สร้างโปรเจกต์แล้ว');
            await goto(`/project/${res.id}`);
        } catch (err) {
            toast.error(err instanceof Error ? err.message : 'สร้างโปรเจกต์ไม่สำเร็จ');
        } finally {
            saving = false;
        }
    }
</script>

<div class="mx-auto flex max-w-4xl flex-col gap-6 p-6 md:p-8">
    <div class="flex items-center justify-between">
        <div>
            <h1 class="text-xl font-bold text-fg">Projects</h1>
            <p class="text-xs text-muted">จัดการบริบทงานและสั่งรัน Agent ผ่าน Remote Command</p>
        </div>
        <Button onclick={() => (openCreate = true)}>
            <Plus class="size-4" />
            <span>สร้าง Project</span>
        </Button>
    </div>

    {#if projects.length === 0}
        <div class="rounded-2xl border border-dashed border-border p-10 text-center text-sm text-muted">
            ยังไม่มีโปรเจกต์ กดปุ่ม "สร้าง Project" เพื่อเริ่มต้น
        </div>
    {:else}
        <div class="grid gap-3 sm:grid-cols-2">
            {#each projects as project (project.id)}
                <div class="flex flex-col justify-between gap-4 rounded-2xl border border-border bg-surface p-4">
                    <a href="/project/{project.id}" class="group">
                        <div class="flex items-center gap-2 font-semibold text-fg group-hover:text-accent">
                            <Database class="size-4 text-sky-400" />
                            <span class="truncate">{project.name}</span>
                        </div>
                        <p class="mt-1 line-clamp-2 text-xs text-muted">
                            {project.description || 'ไม่มีคำอธิบาย'}
                        </p>
                    </a>
                    <div class="flex items-center justify-between border-t border-border pt-3 text-xs text-muted">
                        <span>{project.context.length} chars context</span>
                        <button
                            type="button"
                            onclick={() => deleteProject(project.id)}
                            class="rounded p-1 text-muted hover:bg-surface-2 hover:text-red-400 cursor-pointer"
                            aria-label="ลบ Project"
                        >
                            <Trash class="size-4" />
                        </button>
                    </div>
                </div>
            {/each}
        </div>
    {/if}
</div>

<Dialog bind:open={openCreate} title="สร้าง Project ใหม่">
    <form id="create-project-form" onsubmit={handleCreate} class="flex flex-col gap-4">
        <Input label="ชื่อโปรเจกต์" bind:value={name} required />
        <Input label="คำอธิบาย" bind:value={description} />
        <Textarea label="Context / Notes เริ่มต้น" bind:value={context} rows={4} />
    </form>
    {#snippet footer()}
        <Button variant="ghost" onclick={() => (openCreate = false)}>ยกเลิก</Button>
        <Button type="submit" form="create-project-form" loading={saving}>สร้าง</Button>
    {/snippet}
</Dialog>