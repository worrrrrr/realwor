import { query, command } from '$app/server';
import { z } from 'zod';
import { getSetting, setSetting } from '#lib/server/database';
import { THEME_PRESETS, type ThemeTokens } from '#lib/theme';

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
        ollamaBaseUrl: getSetting('ollama_base_url', 'http://127.0.0.1:11434'),
        defaultModel: getSetting('default_model', 'qwen2.5'),
        theme
    };
});

export const getOllamaModels = query(async () => {
    const baseUrl = getSetting('ollama_base_url', 'http://127.0.0.1:11434').replace(/\/+$/, '');
    try {
        const res = await fetch(`${baseUrl}/api/tags`, {
            signal: AbortSignal.timeout(3000)
        });
        if (!res.ok) {
            return {
                connected: false,
                models: [] as Array<{ name: string; size?: number; modified_at?: string }>,
                error: `HTTP ${res.status}`
            };
        }
        const data = (await res.json()) as {
            models?: Array<{ name: string; size?: number; modified_at?: string }>;
        };
        return {
            connected: true,
            models: data.models ?? [],
            error: undefined
        };
    } catch (err) {
        return {
            connected: false,
            models: [] as Array<{ name: string; size?: number; modified_at?: string }>,
            error: err instanceof Error ? err.message : 'ไม่สามารถเชื่อมต่อ Ollama ได้'
        };
    }
});

const UpdateSettingsSchema = z.object({
    ollamaBaseUrl: z.string().url('กรุณากรอก URL ให้ถูกต้อง เช่น http://127.0.0.1:11434'),
    defaultModel: z.string().min(1, 'กรุณาระบุชื่อโมเดลเริ่มต้น')
});

export const updateSettings = command(
    UpdateSettingsSchema,
    async ({ ollamaBaseUrl, defaultModel }) => {
        setSetting('ollama_base_url', ollamaBaseUrl.replace(/\/+$/, ''));
        setSetting('default_model', defaultModel.trim());
        await getSettings().refresh();
        await getOllamaModels().refresh();
        return { ok: true };
    }
);

export const updateTheme = command(ThemeSchema, async (theme) => {
    setSetting('theme_config', JSON.stringify(theme));
    await getSettings().refresh();
    return { ok: true };
});