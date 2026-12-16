import { query, command } from '$app/server';
import { z } from 'zod';
import { getSetting, setSetting } from '#lib/server/database.ts';
import { getDefaultProviderRecord, getProviderRecord } from '#lib/server/providers.ts';
import { THEME_PRESETS, type ThemeTokens } from '#lib/theme.ts';

const ThemeSchema = z.object({
    id: z.string(),
    name: z.string(),
    mode: z.enum(['dark', 'light']),
    bg: z.string(),
    surface: z.string(),
    surface2: z.string(),
    fg: z.string(),
    muted: z.string(),
    border: z.string(),
    accent: z.string(),
    accentHover: z.string(),
    accentFg: z.string()
});

export const getSettings = query(async () => {
    let theme: ThemeTokens = THEME_PRESETS[0];
    const rawTheme = getSetting('theme_config', '');
    if (rawTheme) {
        try {
            theme = ThemeSchema.parse(JSON.parse(rawTheme));
        } catch {
            theme = THEME_PRESETS[0];
        }
    }

    return {
        defaultProviderId: getSetting('default_provider_id', '') || getDefaultProviderRecord()?.id || '',
        defaultModel: getSetting('default_model', 'qwen2.5'),
        theme
    };
});

const UpdateSettingsSchema = z.object({
    defaultProviderId: z.string().min(1, 'กรุณาเลือก Provider เริ่มต้น'),
    defaultModel: z.string().min(1, 'กรุณาระบุชื่อโมเดลเริ่มต้น')
});

export const updateSettings = command(
    UpdateSettingsSchema,
    async ({ defaultProviderId, defaultModel }) => {
        if (!getProviderRecord(defaultProviderId)) {
            throw new Error('ไม่พบ Provider ที่เลือก');
        }
        setSetting('default_provider_id', defaultProviderId);
        setSetting('default_model', defaultModel.trim());
        await getSettings().refresh();
        return { ok: true };
    }
);

export const updateTheme = command(ThemeSchema, async (theme) => {
    setSetting('theme_config', JSON.stringify(theme));
    await getSettings().refresh();
    return { ok: true };
});
