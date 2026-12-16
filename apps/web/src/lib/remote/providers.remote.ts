import { command, query } from '$app/server';
import { z } from 'zod';
import { db, getSetting, setSetting, type ProviderRecord } from '#lib/server/database.ts';
import {
    fetchProviderModels,
    getDefaultProviderRecord,
    getProviderRecord,
    listProviderRecords,
    probeConfig,
    toProviderSummary
} from '#lib/server/providers.ts';
import type { ProviderSummary } from '#lib/providers.ts';
import { getSettings } from './settings.remote.ts';

const ProviderKindSchema = z.enum(['ollama', 'openai', 'anthropic', 'google', 'openai-compatible']);

function normalizeBaseUrl(value: string): string {
    return value.trim().replace(/\/+$/, '');
}

function getDefaultProviderId(): string {
    return getSetting('default_provider_id', '') || getDefaultProviderRecord()?.id || '';
}

export const getProviders = query(async (): Promise<ProviderSummary[]> => {
    const defaultId = getDefaultProviderId();
    return listProviderRecords().map((provider) => toProviderSummary(provider, defaultId));
});

export const getProviderModels = query(z.string(), async (providerId) => {
    const provider = providerId ? getProviderRecord(providerId) : getDefaultProviderRecord();
    if (!provider) {
        return {
            providerId: '',
            connected: false,
            models: [],
            error: 'ยังไม่มี Provider ที่ตั้งค่าไว้'
        };
    }
    const result = await fetchProviderModels(provider);
    return { providerId: provider.id, ...result };
});

const TestProviderSchema = z.object({
    id: z.string().optional(),
    kind: ProviderKindSchema,
    baseUrl: z.string().url('กรุณากรอก Base URL ให้ถูกต้อง'),
    apiKey: z.string().optional(),
    requiresApiKey: z.boolean().optional()
});

export const testProvider = command(TestProviderSchema, async (input) => {
    return fetchProviderModels(
        probeConfig({
            id: input.id,
            kind: input.kind,
            baseUrl: input.baseUrl,
            apiKey: input.apiKey,
            requiresApiKey: input.requiresApiKey
        })
    );
});

const SaveProviderSchema = z.object({
    id: z.string().optional(),
    name: z.string().trim().min(1, 'กรุณาระบุชื่อ Provider'),
    kind: ProviderKindSchema,
    baseUrl: z.string().url('กรุณากรอก Base URL ให้ถูกต้อง'),
    apiKey: z.string().optional(),
    requiresApiKey: z.boolean().default(false),
    enabled: z.boolean().default(true)
});

export const saveProvider = command(SaveProviderSchema, async (input) => {
    const existing = input.id ? getProviderRecord(input.id) : null;
    const apiKey = input.apiKey?.trim() || existing?.api_key || '';
    if (input.requiresApiKey && !apiKey) {
        throw new Error('Provider นี้ต้องใช้ API key');
    }

    const now = new Date().toISOString();
    const baseUrl = normalizeBaseUrl(input.baseUrl);
    const id = existing?.id ?? input.id?.trim() ?? crypto.randomUUID();

    if (existing) {
        db.prepare(
            `UPDATE providers
             SET name = ?, kind = ?, base_url = ?, api_key = ?, requires_api_key = ?, enabled = ?, updated_at = ?
             WHERE id = ?`
        ).run(
            input.name,
            input.kind,
            baseUrl,
            apiKey,
            input.requiresApiKey ? 1 : 0,
            input.enabled ? 1 : 0,
            now,
            id
        );
    } else {
        db.prepare(
            `INSERT INTO providers
                (id, name, kind, base_url, api_key, requires_api_key, enabled, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)`
        ).run(
            id,
            input.name,
            input.kind,
            baseUrl,
            apiKey,
            input.requiresApiKey ? 1 : 0,
            input.enabled ? 1 : 0,
            now,
            now
        );
    }

    const currentDefault = getSetting('default_provider_id', '');
    if (!currentDefault || !getProviderRecord(currentDefault)) {
        setSetting('default_provider_id', id);
    }

    await getProviders().refresh();
    await getProviderModels('').refresh();
    await getSettings().refresh();
    return { id };
});

export const setDefaultProvider = command(z.string().min(1), async (id) => {
    const provider = getProviderRecord(id);
    if (!provider) throw new Error('ไม่พบ Provider นี้');

    setSetting('default_provider_id', id);
    const probe = await fetchProviderModels(provider);
    let model = getSetting('default_model', '');

    if (probe.connected && probe.models.length > 0 && !probe.models.some((item) => item.id === model)) {
        model = probe.models[0].id;
        setSetting('default_model', model);
    }

    await getProviders().refresh();
    await getProviderModels('').refresh();
    await getSettings().refresh();
    return {
        ok: true,
        connected: probe.connected,
        model,
        models: probe.models.slice(0, 6),
        error: probe.error
    };
});

export const deleteProvider = command(z.string().min(1), async (id) => {
    const records = listProviderRecords();
    if (records.length <= 1) {
        throw new Error('ต้องมี Provider อย่างน้อย 1 รายการ');
    }

    const target = records.find((provider) => provider.id === id);
    if (!target) return { ok: false };

    db.transaction(() => {
        db.prepare('UPDATE agents SET provider_id = NULL WHERE provider_id = ?').run(id);
        db.prepare('DELETE FROM providers WHERE id = ?').run(id);

        const remaining = listProviderRecords();
        const currentDefault = getSetting('default_provider_id', '');
        if (remaining.length > 0 && !remaining.some((provider) => provider.id === currentDefault)) {
            setSetting('default_provider_id', remaining[0].id);
        }
    })();

    await getProviders().refresh();
    await getProviderModels('').refresh();
    await getSettings().refresh();
    return { ok: true };
});

export type { ProviderRecord };
