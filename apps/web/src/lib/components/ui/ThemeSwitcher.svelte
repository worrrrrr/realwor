<script lang="ts">
    import { Check, Palette, Shuffle, Sparkles } from '@lucide/svelte';
    import { applyThemeToDom, generateRandomTheme, THEME_PRESETS, type ThemeTokens } from '#lib/theme.ts';
    import { getSettings, updateTheme } from '#lib/remote/settings.remote.ts';
    import { toast } from '#lib/stores/toast.svelte.ts';
    import Button from './Button.svelte';

    interface Props {
        compact?: boolean;
    }

    let { compact = false }: Props = $props();

    const settings = $derived(await getSettings());
    let draft = $state<ThemeTokens>({ ...THEME_PRESETS[0] });
    let saving = $state(false);
    let showCustom = $state(false);

    $effect(() => {
        draft = { ...settings.theme };
    });

    async function applyAndSave(next: ThemeTokens) {
        draft = { ...next };
        applyThemeToDom(next);
        saving = true;
        try {
            await updateTheme(next);
        } catch {
            toast.error('บันทึกธีมไม่สำเร็จ');
        } finally {
            saving = false;
        }
    }

    function handleRandom(mode?: 'dark' | 'light') {
        const random = generateRandomTheme(mode);
        void applyAndSave(random);
    }

    function handleColorInput(key: keyof Omit<ThemeTokens, 'id' | 'name' | 'mode'>, value: string) {
        const next: ThemeTokens = {
            ...draft,
            id: 'custom',
            name: 'Custom Theme',
            [key]: value
        };
        draft = next;
        applyThemeToDom(next);
    }

    const colorFields: Array<{ key: keyof Omit<ThemeTokens, 'id' | 'name' | 'mode'>; label: string }> = [
        { key: 'bg', label: 'Background' },
        { key: 'surface', label: 'Surface' },
        { key: 'surface2', label: 'Surface 2' },
        { key: 'fg', label: 'Text' },
        { key: 'muted', label: 'Muted Text' },
        { key: 'border', label: 'Border' },
        { key: 'accent', label: 'Accent' },
        { key: 'accentHover', label: 'Accent Hover' },
        { key: 'accentFg', label: 'Accent Text' }
    ];
</script>

<div class="flex flex-col gap-4">
    <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex items-center gap-2 text-sm font-semibold text-fg">
            <Palette class="size-4 text-accent" />
            <span>Theme</span>
        </div>
        <div class="flex items-center gap-1.5">
            <Button size="sm" variant="secondary" onclick={() => handleRandom()} title="สุ่มธีมใหม่">
                <Shuffle class="size-3.5" />
                <span>Random</span>
            </Button>
            {#if !compact}
                <Button size="sm" variant="outline" onclick={() => handleRandom('dark')}>Dark</Button>
                <Button size="sm" variant="outline" onclick={() => handleRandom('light')}>Light</Button>
            {/if}
        </div>
    </div>

    <div class="grid gap-2 {compact ? 'grid-cols-2' : 'grid-cols-2 sm:grid-cols-4'}">
        {#each THEME_PRESETS as preset (preset.id)}
            {@const isSelected = draft.id === preset.id}
            <button
                type="button"
                onclick={() => applyAndSave(preset)}
                class="flex flex-col gap-2 rounded-xl border p-2.5 text-left transition-all cursor-pointer {isSelected
                    ? 'border-accent ring-1 ring-accent'
                    : 'border-border hover:border-muted/50'}"
                style="background-color: {preset.surface}; color: {preset.fg};"
            >
                <div class="flex items-center justify-between gap-1">
                    <span class="truncate text-xs font-medium">{preset.name}</span>
                    {#if isSelected}
                        <Check class="size-3.5 shrink-0" style="color: {preset.accent};" />
                    {/if}
                </div>
                <div class="flex items-center gap-1">
                    <span class="size-3.5 rounded-full border border-white/10" style="background:{preset.bg}"></span>
                    <span class="size-3.5 rounded-full border border-white/10" style="background:{preset.surface2}"></span>
                    <span class="size-3.5 rounded-full border border-white/10" style="background:{preset.accent}"></span>
                </div>
            </button>
        {/each}
    </div>

    <div class="flex items-center justify-between border-t border-border pt-3">
        <button
            type="button"
            onclick={() => (showCustom = !showCustom)}
            class="inline-flex items-center gap-1.5 text-xs font-medium text-accent hover:underline cursor-pointer"
        >
            <Sparkles class="size-3.5" />
            <span>{showCustom ? 'ซ่อน Custom Theme' : 'ปรับแต่งสีเอง (Custom)'}</span>
        </button>

        {#if showCustom}
            <Button size="sm" loading={saving} onclick={() => applyAndSave(draft)}>
                บันทึกธีม Custom
            </Button>
        {/if}
    </div>

    {#if showCustom}
        <div class="grid gap-3 rounded-xl border border-border bg-bg p-3 {compact ? 'grid-cols-1' : 'sm:grid-cols-3'}">
            <div class="{compact ? 'col-span-1' : 'sm:col-span-3'} flex items-center justify-between border-b border-border pb-2">
                <span class="text-xs text-muted">โหมดสีพื้นฐาน</span>
                <div class="flex gap-1.5">
                    <button
                        type="button"
                        onclick={() => applyAndSave({ ...draft, id: 'custom', mode: 'dark' })}
                        class="rounded-md border px-2.5 py-1 text-xs cursor-pointer {draft.mode === 'dark'
                            ? 'border-accent bg-accent/15 text-accent'
                            : 'border-border text-muted'}"
                    >
                        Dark
                    </button>
                    <button
                        type="button"
                        onclick={() => applyAndSave({ ...draft, id: 'custom', mode: 'light' })}
                        class="rounded-md border px-2.5 py-1 text-xs cursor-pointer {draft.mode === 'light'
                            ? 'border-accent bg-accent/15 text-accent'
                            : 'border-border text-muted'}"
                    >
                        Light
                    </button>
                </div>
            </div>

            {#each colorFields as field (field.key)}
                <label class="flex items-center justify-between gap-2 rounded-lg border border-border bg-surface px-2.5 py-1.5 text-xs">
                    <span class="text-muted">{field.label}</span>
                    <div class="flex items-center gap-1.5">
                        <span class="font-mono text-[10px] text-muted">{draft[field.key]}</span>
                        <input
                            type="color"
                            value={draft[field.key]}
                            oninput={(e) => handleColorInput(field.key, e.currentTarget.value)}
                            class="size-6 cursor-pointer rounded border-0 bg-transparent p-0"
                        />
                    </div>
                </label>
            {/each}
        </div>
    {/if}
</div>