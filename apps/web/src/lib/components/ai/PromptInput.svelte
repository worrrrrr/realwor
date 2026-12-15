<script lang="ts">
    import { Send, Square } from '@lucide/svelte';
    import Button from '#lib/components/ui/Button.svelte';
    import Combobox, { type ComboboxItem } from '#lib/components/ui/Combobox.svelte';

    interface Props {
        value?: string;
        streaming?: boolean;
        agents?: ComboboxItem[];
        selectedAgentId?: string;
        models?: ComboboxItem[];
        selectedModel?: string;
        onsubmit: (text: string) => void;
        onstop?: () => void;
        onagentchange?: (agentId: string) => void;
        onmodelchange?: (model: string) => void;
    }

    let {
        value = $bindable(''),
        streaming = false,
        agents = [],
        selectedAgentId = $bindable(''),
        models = [],
        selectedModel = $bindable(''),
        onsubmit,
        onstop,
        onagentchange,
        onmodelchange
    }: Props = $props();

    function handleSubmit(e?: SubmitEvent) {
        e?.preventDefault();
        const text = value.trim();
        if (!text || streaming) return;
        value = '';
        onsubmit(text);
    }

    function handleKeyDown(e: KeyboardEvent) {
        if (e.key === 'Enter' && !e.shiftKey) {
            e.preventDefault();
            handleSubmit();
        }
    }
</script>

<form onsubmit={handleSubmit} class="rounded-2xl border border-border bg-surface p-3 shadow-lg">
    <textarea
        bind:value
        onkeydown={handleKeyDown}
        rows={2}
        placeholder="พิมพ์คำสั่งให้ AI Agent... (Enter เพื่อส่ง, Shift+Enter ขึ้นบรรทัดใหม่)"
        class="w-full resize-none bg-transparent text-sm text-fg placeholder:text-muted focus:outline-none"
    ></textarea>

    <div class="mt-2 flex flex-wrap items-center justify-between gap-2 border-t border-border pt-2.5">
        <div class="flex flex-wrap items-center gap-2">
            {#if agents.length > 0}
                <div class="w-44">
                    <Combobox
                        items={agents}
                        bind:value={selectedAgentId}
                        placeholder="เลือก Agent"
                        onchange={onagentchange}
                    />
                </div>
            {/if}
            {#if models.length > 0}
                <div class="w-44">
                    <Combobox
                        items={models}
                        bind:value={selectedModel}
                        placeholder="โมเดลเริ่มต้น"
                        clearable
                        onchange={onmodelchange}
                    />
                </div>
            {/if}
        </div>

        {#if streaming}
            <Button type="button" variant="danger" size="sm" onclick={onstop}>
                <Square class="size-3.5" />
                <span>หยุด</span>
            </Button>
        {:else}
            <Button type="submit" variant="primary" size="sm" disabled={!value.trim()}>
                <Send class="size-3.5" />
                <span>ส่ง</span>
            </Button>
        {/if}
    </div>
</form>