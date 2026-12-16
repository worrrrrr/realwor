export type ProviderKind = 'ollama' | 'openai' | 'anthropic' | 'google' | 'openai-compatible';

export interface ProviderTemplate {
    id: string;
    name: string;
    kind: ProviderKind;
    baseUrl: string;
    requiresApiKey: boolean;
    description: string;
}

export const PROVIDER_TEMPLATES: ProviderTemplate[] = [
    {
        id: 'openai',
        name: 'OpenAI',
        kind: 'openai',
        baseUrl: 'https://api.openai.com/v1',
        requiresApiKey: true,
        description: 'GPT models via the OpenAI API'
    },
    {
        id: 'anthropic',
        name: 'Anthropic',
        kind: 'anthropic',
        baseUrl: 'https://api.anthropic.com/v1',
        requiresApiKey: true,
        description: 'Claude models via the Anthropic API'
    },
    {
        id: 'google',
        name: 'Google Gemini',
        kind: 'google',
        baseUrl: 'https://generativelanguage.googleapis.com/v1beta',
        requiresApiKey: true,
        description: 'Gemini models via Google AI Studio'
    },
    {
        id: 'deepseek',
        name: 'DeepSeek',
        kind: 'openai-compatible',
        baseUrl: 'https://api.deepseek.com',
        requiresApiKey: true,
        description: 'DeepSeek chat and reasoner models'
    },
    {
        id: 'openrouter',
        name: 'OpenRouter',
        kind: 'openai-compatible',
        baseUrl: 'https://openrouter.ai/api/v1',
        requiresApiKey: true,
        description: 'One API for hundreds of hosted models'
    },
    {
        id: 'groq',
        name: 'Groq',
        kind: 'openai-compatible',
        baseUrl: 'https://api.groq.com/openai/v1',
        requiresApiKey: true,
        description: 'Fast inference on open models'
    },
    {
        id: 'ollama',
        name: 'Ollama',
        kind: 'ollama',
        baseUrl: 'http://127.0.0.1:11434',
        requiresApiKey: false,
        description: 'Local models on your machine'
    },
    {
        id: 'custom',
        name: 'Custom OpenAI-compatible',
        kind: 'openai-compatible',
        baseUrl: '',
        requiresApiKey: false,
        description: 'LM Studio, vLLM, LiteLLM, or any OpenAI-compatible endpoint'
    }
];

export const PROVIDER_KINDS: Array<{ value: ProviderKind; label: string; description: string }> = [
    { value: 'openai', label: 'OpenAI', description: 'OpenAI Responses API' },
    { value: 'anthropic', label: 'Anthropic', description: 'Anthropic Messages API' },
    { value: 'google', label: 'Google', description: 'Google Generative AI API' },
    { value: 'openai-compatible', label: 'OpenAI-compatible', description: 'OpenAI Chat Completions API' },
    { value: 'ollama', label: 'Ollama', description: 'Ollama local API' }
];

export function providerKindLabel(kind: string): string {
    return PROVIDER_KINDS.find((item) => item.value === kind)?.label ?? kind;
}

export function providerTone(kind: string): string {
    switch (kind) {
        case 'openai':
            return 'bg-emerald-500/15 text-emerald-500';
        case 'anthropic':
            return 'bg-amber-500/15 text-amber-500';
        case 'google':
            return 'bg-sky-500/15 text-sky-400';
        case 'ollama':
            return 'bg-violet-500/15 text-violet-400';
        default:
            return 'bg-slate-500/15 text-slate-400';
    }
}

export function requiresApiKeyForKind(kind: ProviderKind): boolean {
    return kind === 'openai' || kind === 'anthropic' || kind === 'google';
}

export interface ProviderSummary {
    id: string;
    name: string;
    kind: ProviderKind;
    baseUrl: string;
    enabled: boolean;
    requiresApiKey: boolean;
    hasApiKey: boolean;
    apiKeyHint?: string;
    isDefault: boolean;
    createdAt: string;
    updatedAt: string;
}

export interface ProviderModel {
    id: string;
    name: string;
    description?: string;
    size?: number;
}

export interface ProviderProbeResult {
    connected: boolean;
    models: ProviderModel[];
    error?: string;
}

export function providerApiKeyHint(apiKey: string): string | undefined {
    if (!apiKey) return undefined;
    if (apiKey.length <= 4) return '••••';
    return `••••${apiKey.slice(-4)}`;
}
