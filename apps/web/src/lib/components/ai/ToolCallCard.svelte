<script lang="ts">
    import type { TraceStep } from '#lib/types.ts';
    import Trace from './Trace.svelte';

    interface Props {
        part: Record<string, unknown>;
    }

    let { part }: Props = $props();

    const toolName = $derived.by(() => {
        if (typeof part.toolName === 'string') return part.toolName;
        if (typeof part.type === 'string' && part.type.startsWith('tool-')) {
            return part.type.slice(5);
        }
        return 'tool';
    });

    const status = $derived(String(part.state ?? 'input-available'));
    const isDone = $derived(status === 'output-available');
    const isError = $derived(status === 'output-error');

    const step = $derived<TraceStep>({
        id: toolName,
        kind: 'tool',
        title: toolName,
        status: isError ? 'error' : isDone ? 'success' : 'running',
        input: part.input,
        output: part.output,
        error: part.errorText ? String(part.errorText) : undefined
    });
</script>

<div class="my-1.5">
    <Trace steps={[step]} />
</div>
