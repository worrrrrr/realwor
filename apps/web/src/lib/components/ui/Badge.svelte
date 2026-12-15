<script lang="ts">
    import type { Snippet } from 'svelte';

    type Variant = 'default' | 'brand' | 'success' | 'warning' | 'danger';

    interface Props {
        variant?: Variant;
        class?: string;
        children?: Snippet;
    }

    let { variant = 'default', class: className = '', children }: Props = $props();

    const variantClasses: Record<Variant, string> = {
        default: 'border-border bg-surface-2 text-muted',
        brand: 'border-accent/30 bg-accent/15 text-accent',
        success: 'border-emerald-500/30 bg-emerald-500/15 text-emerald-500',
        warning: 'border-amber-500/30 bg-amber-500/15 text-amber-500',
        danger: 'border-red-500/30 bg-red-500/15 text-red-500'
    };
</script>

<span
    class="inline-flex items-center gap-1 rounded-md border px-2 py-0.5 text-[11px] font-medium {variantClasses[variant]} {className}"
>
    {@render children?.()}
</span>