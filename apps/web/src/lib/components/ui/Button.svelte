<script lang="ts">
    import type { Snippet } from 'svelte';
    import type { HTMLButtonAttributes } from 'svelte/elements';
    import { LoaderCircle } from '@lucide/svelte';

    type Variant = 'primary' | 'secondary' | 'outline' | 'ghost' | 'danger';
    type Size = 'sm' | 'md' | 'lg' | 'icon';

    interface Props extends HTMLButtonAttributes {
        variant?: Variant;
        size?: Size;
        loading?: boolean;
        class?: string;
        children?: Snippet;
    }

    let {
        variant = 'primary',
        size = 'md',
        loading = false,
        disabled = false,
        type = 'button',
        class: className = '',
        children,
        ...rest
    }: Props = $props();

    const variantClasses: Record<Variant, string> = {
        primary: 'bg-accent text-accent-fg hover:bg-accent-hover border-transparent shadow-sm',
        secondary: 'bg-surface-2 text-fg hover:opacity-90 border-border',
        outline: 'bg-transparent text-fg hover:bg-surface-2 border-border',
        ghost: 'bg-transparent text-muted hover:bg-surface-2 hover:text-fg border-transparent',
        danger: 'bg-red-600 text-white hover:bg-red-500 border-transparent'
    };

    const sizeClasses: Record<Size, string> = {
        sm: 'h-8 px-2.5 text-xs gap-1.5',
        md: 'h-9 px-3.5 text-sm gap-2',
        lg: 'h-10 px-4 text-sm gap-2',
        icon: 'size-9 p-0 justify-center'
    };
</script>

<button
    {type}
    disabled={disabled || loading}
    class="inline-flex items-center justify-center rounded-lg border font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent disabled:pointer-events-none disabled:opacity-50 cursor-pointer {variantClasses[variant]} {sizeClasses[size]} {className}"
    {...rest}
>
    {#if loading}
        <LoaderCircle class="size-4 animate-spin shrink-0" />
    {/if}
    {@render children?.()}
</button>