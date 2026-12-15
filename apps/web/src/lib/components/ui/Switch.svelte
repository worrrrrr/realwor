<script lang="ts">
    interface Props {
        checked?: boolean;
        disabled?: boolean;
        label?: string;
        onchange?: (checked: boolean) => void;
    }

    let { checked = $bindable(false), disabled = false, label, onchange }: Props = $props();

    function toggle() {
        if (disabled) return;
        checked = !checked;
        onchange?.(checked);
    }
</script>

<button
    type="button"
    role="switch"
    aria-checked={checked}
    aria-label={label ?? 'Toggle'}
    {disabled}
    onclick={toggle}
    class="inline-flex items-center gap-2.5 cursor-pointer disabled:cursor-not-allowed disabled:opacity-50"
>
    <span
        class="relative inline-flex h-5 w-9 shrink-0 items-center rounded-full border transition-colors {checked
            ? 'border-accent bg-accent'
            : 'border-border bg-surface-2'}"
    >
        <span
            class="inline-block size-3.5 rounded-full bg-white shadow-sm transition-transform {checked
                ? 'translate-x-4'
                : 'translate-x-0.5'}"
        ></span>
    </span>
    {#if label}
        <span class="text-sm text-fg">{label}</span>
    {/if}
</button>