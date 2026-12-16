import { createAnthropic } from '@ai-sdk/anthropic';
import { createGoogle } from '@ai-sdk/google';
import { createOpenAI } from '@ai-sdk/openai';
import { createOpenAICompatible } from '@ai-sdk/openai-compatible';
import { createOllama } from 'ai-sdk-ollama';
import { db, getSetting, type ProviderRecord } from './database.ts';
import {
    providerApiKeyHint,
    providerKindLabel,
    type ProviderModel,
    type ProviderProbeResult,
    type ProviderSummary
} from '../providers.ts';

export function listProviderRecords(): ProviderRecord[] {
    return db.query('SELECT * FROM providers ORDER BY created_at ASC').all() as ProviderRecord[];
}

export function getProviderRecord(id: string): ProviderRecord | null {
    return (db.query('SELECT * FROM providers WHERE id = ?').get(id) as ProviderRecord | null) ?? null;
}

export function getDefaultProviderRecord(): ProviderRecord | null {
    const defaultId = getSetting('default_provider_id', '');
    if (defaultId) {
        const provider = getProviderRecord(defaultId);
        if (provider) return provider;
    }
    return (
        (db.query('SELECT * FROM providers ORDER BY created_at ASC LIMIT 1').get() as
            | ProviderRecord
            | null) ?? null
    );
}

export function toProviderSummary(record: ProviderRecord, defaultProviderId: string): ProviderSummary {
    return {
        id: record.id,
        name: record.name,
        kind: record.kind,
        baseUrl: record.base_url,
        enabled: record.enabled === 1,
        requiresApiKey: record.requires_api_key === 1,
        hasApiKey: Boolean(record.api_key),
        apiKeyHint: providerApiKeyHint(record.api_key),
        isDefault: record.id === defaultProviderId,
        createdAt: record.created_at,
        updatedAt: record.updated_at
    };
}

function normalizeBaseUrl(value: string): string {
    return value.trim().replace(/\/+$/, '');
}

function providerForRequest(config: {
    kind: ProviderRecord['kind'];
    base_url: string;
    api_key: string;
    requires_api_key: number;
}): ProviderRecord {
    return {
        ...config,
        id: 'probe',
        name: providerKindLabel(config.kind),
        enabled: 1,
        created_at: '',
        updated_at: ''
    };
}

export async function fetchProviderModels(
    provider: Pick<ProviderRecord, 'kind' | 'base_url' | 'api_key' | 'requires_api_key'>
): Promise<ProviderProbeResult> {
    const baseUrl = normalizeBaseUrl(provider.base_url);
    if (!baseUrl) {
        return { connected: false, models: [], error: 'กรุณาระบุ Base URL' };
    }

    if (provider.requires_api_key === 1 && !provider.api_key) {
        return { connected: false, models: [], error: 'Provider นี้ต้องใช้ API key' };
    }

    const headers: Record<string, string> = { Accept: 'application/json' };

    try {
        let url = `${baseUrl}/models`;
        switch (provider.kind) {
            case 'ollama':
                url = `${baseUrl}/api/tags`;
                break;
            case 'openai':
            case 'openai-compatible':
                if (provider.api_key) headers.Authorization = `Bearer ${provider.api_key}`;
                break;
            case 'anthropic':
                headers['x-api-key'] = provider.api_key;
                headers['anthropic-version'] = '2023-06-01';
                url = `${baseUrl}/models?limit=1000`;
                break;
            case 'google':
                url = `${baseUrl}/models?key=${encodeURIComponent(provider.api_key)}&pageSize=1000`;
                break;
        }

        const response = await fetch(url, {
            headers,
            signal: AbortSignal.timeout(10_000)
        });
        const raw = await response.text();
        let data: Record<string, any> | null = null;
        try {
            data = raw ? JSON.parse(raw) : null;
        } catch {
            data = null;
        }

        if (!response.ok) {
            const message =
                data?.error?.message ??
                data?.message ??
                data?.error ??
                `HTTP ${response.status}${raw ? ` — ${raw.slice(0, 160)}` : ''}`;
            return {
                connected: false,
                models: [],
                error: typeof message === 'string' ? message : JSON.stringify(message)
            };
        }

        let models: ProviderModel[] = [];
        if (provider.kind === 'ollama') {
            const rows = Array.isArray(data?.models) ? data.models : [];
            models = rows.map((row: Record<string, any>) => ({
                id: String(row.name ?? row.model ?? ''),
                name: String(row.name ?? row.model ?? ''),
                description: [row.details?.parameter_size, row.details?.quantization_level]
                    .filter(Boolean)
                    .join(' · ') || undefined,
                size: typeof row.size === 'number' ? row.size : undefined
            }));
        } else if (provider.kind === 'anthropic') {
            const rows = Array.isArray(data?.data) ? data.data : [];
            models = rows.map((row: Record<string, any>) => ({
                id: String(row.id ?? ''),
                name: String(row.display_name ?? row.id ?? ''),
                description: 'Anthropic'
            }));
        } else if (provider.kind === 'google') {
            const rows = Array.isArray(data?.models) ? data.models : [];
            models = rows
                .filter(
                    (row: Record<string, any>) =>
                        !Array.isArray(row.supportedGenerationMethods) ||
                        row.supportedGenerationMethods.includes('generateContent')
                )
                .map((row: Record<string, any>) => {
                    const id = String(row.name ?? '').replace(/^models\//, '');
                    return {
                        id,
                        name: String(row.displayName ?? id),
                        description: row.description ? String(row.description).slice(0, 140) : undefined
                    };
                });
        } else {
            const rows = Array.isArray(data?.data) ? data.data : [];
            models = rows.map((row: Record<string, any>) => ({
                id: String(row.id ?? ''),
                name: String(row.id ?? ''),
                description: row.owned_by ? `owned by ${row.owned_by}` : undefined
            }));
        }

        models = models
            .filter((model) => model.id.length > 0)
            .sort((a, b) => a.name.localeCompare(b.name));

        return { connected: true, models };
    } catch (error) {
        return {
            connected: false,
            models: [],
            error: error instanceof Error ? error.message : 'ไม่สามารถเชื่อมต่อ Provider ได้'
        };
    }
}

export function createProviderModel(provider: ProviderRecord, modelId: string) {
    const baseURL = normalizeBaseUrl(provider.base_url);
    const apiKey = provider.api_key || undefined;

    switch (provider.kind) {
        case 'ollama':
            return createOllama({ baseURL })(modelId);
        case 'openai':
            return createOpenAI({ apiKey, baseURL })(modelId);
        case 'anthropic':
            return createAnthropic({ apiKey, baseURL })(modelId);
        case 'google':
            return createGoogle({ apiKey, baseURL })(modelId);
        case 'openai-compatible': {
            const settings: Parameters<typeof createOpenAICompatible>[0] = {
                name: provider.name || 'openai-compatible',
                baseURL
            };
            if (apiKey) settings.apiKey = apiKey;
            return createOpenAICompatible(settings)(modelId);
        }
        default:
            throw new Error(`Unsupported provider kind: ${provider.kind}`);
    }
}

export function probeConfig(config: {
    id?: string;
    kind: ProviderRecord['kind'];
    baseUrl: string;
    apiKey?: string;
    requiresApiKey?: boolean;
}): ProviderRecord {
    const existing = config.id ? getProviderRecord(config.id) : null;
    return providerForRequest({
        kind: config.kind,
        base_url: config.baseUrl,
        api_key: config.apiKey?.trim() || existing?.api_key || '',
        requires_api_key: (config.requiresApiKey ?? existing?.requires_api_key === 1) ? 1 : 0
    });
}
