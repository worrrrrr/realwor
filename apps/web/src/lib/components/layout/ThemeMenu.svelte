<script lang="ts">
    import { Check, Palette, Shuffle } from '@lucide/svelte';
    import Popover from '#lib/components/ui/Popover.svelte';
    import {
        applyThemeToDom,
        generateRandomTheme,
        THEME_PRESETS,
        type ThemeTokens
    } from '#lib/theme.ts';
    import { getSettings, updateTheme } from '#lib/remote/settings.remote.ts';
    import { toast } from '#lib/stores/toast.svelte.ts';

    const settings = $derived(await getSettings());
    const currentThemeId = $derived(settings.theme.id);
    let busy = $state(false);

    async function selectTheme(theme: ThemeTokens, close: () => void) {
        if (busy) return;
        busy = true;
        applyThemeToDom(theme);
        try {
            await updateTheme(theme);
            close();
        } catch {
            toast.error('บันทึกธีมไม่สำเร็จ');
        } finally {
            busy = false;
        }
    }
</script>

<Popover side="top" align="start" class="w-9">
    {#snippet trigger({ toggle, open })}
        <button
            type="button"
            onclick={() => toggle()}
            title="Theme"
            aria-label="เลือกธีมสี"
            aria-expanded={open}
            class="flex size-9 items-center justify-center rounded-xl transition-colors {open
                ? 'bg-surface-2 text-fg'
                : 'text-muted hover:bg-surface-2 hover:text-fg'}"
        >
            <Palette class="size-4.5" />
        </button>
    {/snippet}

    {#snippet children({ close })}
        <div class="w-72 px-0.5 pb-0.5">
            <div class="flex items-center justify-between gap-2 px-1.5 pb-1.5">
                <div class="min-w-0">
                    <p class="text-[11px] font-semibold text-fg">Theme</p>
                    <p class="truncate text-[10px] text-muted">{settings.theme.name}</p>
                </div>
                <button
                    type="button"
                    disabled={busy}
                    onclick={() => selectTheme(generateRandomTheme(), close)}
                    class="inline-flex shrink-0 items-center gap-1 rounded-md border border-border px-1.5 py-1 text-[10px] text-muted transition-colors hover:bg-surface-2 hover:text-fg disabled:opacity-50"
                >
                    <Shuffle class="size-3" />
                    <span>Random</span>
                </button>
            </div>

            <div class="grid grid-cols-2 gap-1">
                {#each THEME_PRESETS as preset (preset.id)}
                    <button
                        type="button"
                        disabled={busy}
                        onclick={() => selectTheme(preset, close)}
                        title={preset.name}
                        class="flex min-w-0 items-center gap-2 rounded-lg border px-2 py-1.5 text-left transition-colors disabled:opacity-50 {currentThemeId ===
                        preset.id
                            ? 'border-accent bg-accent/5'
                            : 'border-transparent hover:bg-surface-2/70'}"
                    >
                        <span class="flex shrink-0 items-center gap-0.5">
                            <span class="size-2.5 rounded-full border border-black/10" style="background:{preset.bg}"></span>
                            <span class="size-2.5 rounded-full border border-black/10" style="background:{preset.surface2}"></span>
                            <span class="size-2.5 rounded-full border border-black/10" style="background:{preset.accent}"></span>
                        </span>
                        <span class="min-w-0 flex-1 truncate text-[10px] text-fg">
                            {preset.name.replace(' (Light)', '')}
                        </span>
                        {#if currentThemeId === preset.id}
                            <Check class="size-3 shrink-0 text-accent" />
                        {/if}
                    </button>
                {/each}
            </div>
        </div>
    {/snippet}
</Popover>
