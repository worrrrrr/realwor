<script lang="ts">
    import { goto } from '$app/navigation';
    import { page } from '$app/state';
    import { ArrowLeft, MessageSquare, Play, Save } from '@lucide/svelte';
    import Button from '#lib/components/ui/Button.svelte';
    import Combobox from '#lib/components/ui/Combobox.svelte';
    import Input from '#lib/components/ui/Input.svelte';
    import Textarea from '#lib/components/ui/Textarea.svelte';
    import { getAgents } from '#lib/remote/agents.remote';
    import { createChat } from '#lib/remote/chats.remote';
    import { getProject, runProjectAgentTask, saveProject } from '#lib/remote/projects.remote';
    import { toast } from '#lib/stores/toast.svelte';

    const projectId = $derived(page.params.id ?? '');
    const project = $derived(await getProject(projectId));
    const agents = $derived(await getAgents());

    let name = $state('');
    let description = $state('');
    let context = $state('');
    let defaultAgentId = $state('');
    let saving = $state(false);

    let taskPrompt = $state('');
    let runningTask = $state(false);
    let taskOutput = $state('');

    $effect(() => {
        if (!project) return;
        name = project.name;
        description = project.description;
        context = project.context;
        defaultAgentId = project.default_agent_id ?? '';
    });

    const agentItems = $derived(agents.map((a) => ({ value: a.id, label: a.name, description: a.model })));

    async function handleSave(e: SubmitEvent) {
        e.preventDefault();
        if (!project) return;
        saving = true;
        try {
            await saveProject({
                id: project.id,
                name,
                description,
                context,
                default_agent_id: defaultAgentId || null
            });
            toast.success('บันทึกโปรเจกต์เรียบร้อย');
        } catch (err) {
            toast.error(err instanceof Error ? err.message : 'บันทึกไม่สำเร็จ');
        } finally {
            saving = false;
        }
    }

    async function handleRunTask(e: SubmitEvent) {
        e.preventDefault();
        if (!project || !taskPrompt.trim()) return;
        runningTask = true;
        taskOutput = '';
        try {
            const res = await runProjectAgentTask({
                projectId: project.id,
                agentId: defaultAgentId || null,
                prompt: taskPrompt
            });
            taskOutput = res.text;
            toast.success(`เสร็จสิ้น (${res.stepCount} steps)`);
        } catch (err) {
            toast.error(err instanceof Error ? err.message : 'รัน Agent ไม่สำเร็จ');
        } finally {
            runningTask = false;
        }
    }

    async function openProjectChat() {
        if (!project) return;
        const chat = await createChat({
            title: `${project.name} Chat`,
            agentId: defaultAgentId || null,
            projectId: project.id
        });
        await goto(`/chat/${chat.id}`);
    }
</script>

<div class="mx-auto flex max-w-3xl flex-col gap-6 p-6 md:p-8">
    <div class="flex items-center justify-between">
        <a href="/project" class="inline-flex items-center gap-1.5 text-xs text-zinc-400 hover:text-zinc-100">
            <ArrowLeft class="size-3.5" />
            <span>กลับไปหน้า Projects</span>
        </a>
        {#if project}
            <Button size="sm" variant="secondary" onclick={openProjectChat}>
                <MessageSquare class="size-3.5" />
                <span>เปิดแชทในโปรเจกต์นี้</span>
            </Button>
        {/if}
    </div>

    {#if !project}
        <div class="rounded-2xl border border-zinc-800 bg-zinc-900/50 p-8 text-center text-sm text-zinc-400">
            ไม่พบโปรเจกต์นี้
        </div>
    {:else}
        <form onsubmit={handleSave} class="flex flex-col gap-4 rounded-2xl border border-zinc-800 bg-zinc-900/60 p-5">
            <h1 class="text-lg font-bold text-zinc-100">รายละเอียดโปรเจกต์</h1>
            <Input label="ชื่อโปรเจกต์" bind:value={name} required />
            <Input label="คำอธิบาย" bind:value={description} />
            <div class="flex flex-col gap-1.5">
                <span class="text-xs font-medium text-zinc-300">Default Agent</span>
                <Combobox items={agentItems} bind:value={defaultAgentId} clearable placeholder="ใช้ Agent หลัก" />
            </div>
            <Textarea label="Project Context / Notes" bind:value={context} rows={6} />
            <div class="flex justify-end">
                <Button type="submit" loading={saving}>
                    <Save class="size-4" />
                    <span>บันทึก</span>
                </Button>
            </div>
        </form>

        <form onsubmit={handleRunTask} class="flex flex-col gap-4 rounded-2xl border border-zinc-800 bg-zinc-900/60 p-5">
            <div>
                <h2 class="text-sm font-semibold text-zinc-100">One-shot Agent Command</h2>
                <p class="text-xs text-zinc-400">สั่ง Agent ทำงานอัตโนมัติ (Non-streaming) ผ่าน SvelteKit Remote Command</p>
            </div>
            <Textarea
                bind:value={taskPrompt}
                rows={3}
                placeholder="เช่น สรุปบริบทโปรเจกต์นี้ หรือคำนวณและบันทึกลงใน Project Notes"
            />
            <div class="flex justify-end">
                <Button type="submit" variant="primary" loading={runningTask} disabled={!taskPrompt.trim()}>
                    <Play class="size-4" />
                    <span>รันคำสั่ง</span>
                </Button>
            </div>
            {#if taskOutput}
                <div class="rounded-xl border border-zinc-800 bg-zinc-950 p-4 text-sm whitespace-pre-wrap text-zinc-200">
                    {taskOutput}
                </div>
            {/if}
        </form>
    {/if}
</div>