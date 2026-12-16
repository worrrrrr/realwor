<script lang="ts">
    import type { Snippet } from 'svelte';

    type Variant = 'plain' | 'surface' | 'muted' | 'subtle';
    type Padding = 'none' | 'sm' | 'md' | 'lg';
    type Radius = 'none' | 'lg' | 'xl' | '2xl';

    interface Props {
        variant?: Variant;
        padding?: Padding;
        radius?: Radius;
        bordered?: boolean;
        class?: string;
        children?: Snippet;
    }

    let {
        variant = 'surface',
        padding = 'md',
        radius = '2xl',
        bordered = true,
        class: className = '',
        children
    }: Props = $props();

    const variants: Record<Variant, string> = {
        plain: '',
        surface: 'bg-surface',
        muted: 'bg-bg',
        subtle: 'bg-surface-2'
    };

    const paddings: Record<Padding, string> = {
        none: '',
        sm: 'p-3',
        md: 'p-4',
        lg: 'p-5'
    };

    const radii: Record<Radius, string> = {
        none: '',
        lg: 'rounded-lg',
        xl: 'rounded-xl',
        '2xl': 'rounded-2xl'
    };
</script>

<div
    class="min-w-0 {variants[variant]} {paddings[padding]} {radii[radius]} {bordered
        ? 'border border-border'
        : ''} {className}"
>
    {@render children?.()}
</div>
