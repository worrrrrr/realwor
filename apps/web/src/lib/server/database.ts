import { Database } from 'bun:sqlite';
import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import type { ProviderKind } from '../providers.ts';

const dataDir = resolve(process.cwd(), 'data');
mkdirSync(dataDir, { recursive: true });

export const db = new Database(resolve(dataDir, 'app.sqlite'), { create: true });

db.run(`
    PRAGMA journal_mode = WAL;
    PRAGMA foreign_keys = ON;

    CREATE TABLE IF NOT EXISTS settings (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );

    CREATE TABLE IF NOT EXISTS providers (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        kind TEXT NOT NULL,
        base_url TEXT NOT NULL,
        api_key TEXT NOT NULL DEFAULT '',
        requires_api_key INTEGER NOT NULL DEFAULT 0,
        enabled INTEGER NOT NULL DEFAULT 1,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );

    CREATE TABLE IF NOT EXISTS agents (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        description TEXT NOT NULL DEFAULT '',
        instructions TEXT NOT NULL,
        provider_id TEXT REFERENCES providers(id) ON DELETE SET NULL,
        model TEXT NOT NULL,
        temperature REAL NOT NULL DEFAULT 0.7,
        max_steps INTEGER NOT NULL DEFAULT 10,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );

    CREATE TABLE IF NOT EXISTS skills (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        description TEXT NOT NULL,
        kind TEXT NOT NULL DEFAULT 'builtin',
        config TEXT NOT NULL DEFAULT '{}',
        enabled INTEGER NOT NULL DEFAULT 1,
        created_at TEXT NOT NULL
    );

    CREATE TABLE IF NOT EXISTS agent_skills (
        agent_id TEXT NOT NULL,
        skill_id TEXT NOT NULL,
        PRIMARY KEY (agent_id, skill_id),
        FOREIGN KEY (agent_id) REFERENCES agents(id) ON DELETE CASCADE,
        FOREIGN KEY (skill_id) REFERENCES skills(id) ON DELETE CASCADE
    );

    CREATE TABLE IF NOT EXISTS projects (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        description TEXT NOT NULL DEFAULT '',
        context TEXT NOT NULL DEFAULT '',
        default_agent_id TEXT,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        FOREIGN KEY (default_agent_id) REFERENCES agents(id) ON DELETE SET NULL
    );

    CREATE TABLE IF NOT EXISTS chats (
        id TEXT PRIMARY KEY,
        title TEXT NOT NULL,
        agent_id TEXT,
        project_id TEXT,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        FOREIGN KEY (agent_id) REFERENCES agents(id) ON DELETE SET NULL,
        FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE SET NULL
    );

    CREATE TABLE IF NOT EXISTS messages (
        id TEXT PRIMARY KEY,
        chat_id TEXT NOT NULL,
        role TEXT NOT NULL,
        parts TEXT NOT NULL,
        created_at TEXT NOT NULL,
        FOREIGN KEY (chat_id) REFERENCES chats(id) ON DELETE CASCADE
    );
`);

export interface AgentRecord {
    id: string;
    name: string;
    description: string;
    instructions: string;
    provider_id: string | null;
    model: string;
    temperature: number;
    max_steps: number;
    created_at: string;
    updated_at: string;
}

export interface ProviderRecord {
    id: string;
    name: string;
    kind: ProviderKind;
    base_url: string;
    api_key: string;
    requires_api_key: number;
    enabled: number;
    created_at: string;
    updated_at: string;
}

export interface SkillRecord {
    id: string;
    name: string;
    description: string;
    kind: 'builtin' | 'webhook' | 'prompt';
    config: string;
    enabled: number;
    created_at: string;
}

export interface ProjectRecord {
    id: string;
    name: string;
    description: string;
    context: string;
    default_agent_id: string | null;
    created_at: string;
    updated_at: string;
}

export interface ChatRecord {
    id: string;
    title: string;
    agent_id: string | null;
    project_id: string | null;
    created_at: string;
    updated_at: string;
}

export interface MessageRecord {
    id: string;
    chat_id: string;
    role: 'user' | 'assistant' | 'system';
    parts: string;
    created_at: string;
}

function seedDefaults() {
    const now = new Date().toISOString();

    const insertSetting = db.prepare(
        'INSERT OR IGNORE INTO settings (key, value, updated_at) VALUES (?, ?, ?)'
    );
    insertSetting.run('ollama_base_url', 'http://127.0.0.1:11434', now);
    insertSetting.run('default_model', 'qwen2.5', now);

    const providerColumns = db.query('PRAGMA table_info(providers)').all() as Array<{ name: string }>;
    if (!providerColumns.some((column) => column.name === 'requires_api_key')) {
        db.run('ALTER TABLE providers ADD COLUMN requires_api_key INTEGER NOT NULL DEFAULT 0');
    }

    const providerCount = db.query('SELECT COUNT(*) as count FROM providers').get() as { count: number };
    if (providerCount.count === 0) {
        const legacyBase =
            (
                db.query("SELECT value FROM settings WHERE key = 'ollama_base_url'").get() as
                    | { value: string }
                    | null
            )?.value ?? 'http://127.0.0.1:11434';
        db.prepare(
            `INSERT INTO providers (id, name, kind, base_url, api_key, requires_api_key, enabled, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)`
        ).run(
            'provider-ollama',
            'Ollama (local)',
            'ollama',
            legacyBase.replace(/\/+$/, ''),
            '',
            0,
            1,
            now,
            now
        );
    }

    const firstProvider = db.query('SELECT id FROM providers ORDER BY created_at ASC LIMIT 1').get() as
        | { id: string }
        | null;

    if (firstProvider) {
        const currentDefault = db
            .query("SELECT value FROM settings WHERE key = 'default_provider_id'")
            .get() as { value: string } | null;
        const validDefault = currentDefault
            ? db.query('SELECT id FROM providers WHERE id = ?').get(currentDefault.value)
            : null;
        if (!validDefault) {
            db.prepare(
                `INSERT INTO settings (key, value, updated_at) VALUES ('default_provider_id', ?, ?)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at`
            ).run(firstProvider.id, now);
        }
    }

    // Migrate agents created before providers existed.
    const agentColumns = db.query('PRAGMA table_info(agents)').all() as Array<{ name: string }>;
    if (!agentColumns.some((column) => column.name === 'provider_id')) {
        db.run('ALTER TABLE agents ADD COLUMN provider_id TEXT REFERENCES providers(id) ON DELETE SET NULL');
    }
    if (firstProvider) {
        db.prepare('UPDATE agents SET provider_id = ? WHERE provider_id IS NULL').run(firstProvider.id);
    }

    const agentCount = db.query('SELECT COUNT(*) as count FROM agents').get() as { count: number };
    if (agentCount.count === 0) {
        db.prepare(
            `INSERT INTO agents (id, name, description, instructions, provider_id, model, temperature, max_steps, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`
        ).run(
            'default-assistant',
            'Workspace Assistant',
            'ผู้ช่วยหลักที่ใช้งาน Tools และช่วยจัดการงานในโปรเจกต์ได้',
            'You are a concise, accurate AI assistant. Use available tools when needed to verify calculations, dates, or project context. Respond in the same language as the user.',
            firstProvider?.id ?? null,
            'qwen2.5',
            0.7,
            10,
            now,
            now
        );
    }

    const skillCount = db.query('SELECT COUNT(*) as count FROM skills').get() as { count: number };
    if (skillCount.count === 0) {
        const insertSkill = db.prepare(
            `INSERT INTO skills (id, name, description, kind, config, enabled, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)`
        );
        insertSkill.run(
            'skill-calc',
            'Calculator',
            'คำนวณนิพจน์คณิตศาสตร์อย่างแม่นยำ',
            'builtin',
            JSON.stringify({ tool: 'calculate' }),
            1,
            now
        );
        insertSkill.run(
            'skill-time',
            'Current DateTime',
            'ดึงวันและเวลาปัจจุบันของระบบ',
            'builtin',
            JSON.stringify({ tool: 'getCurrentTime' }),
            1,
            now
        );
        insertSkill.run(
            'skill-project-note',
            'Project Context Reader',
            'อ่านข้อมูลและบันทึกของโปรเจกต์ที่กำลังทำงานอยู่',
            'builtin',
            JSON.stringify({ tool: 'readProjectContext' }),
            1,
            now
        );

        const linkSkill = db.prepare(
            'INSERT OR IGNORE INTO agent_skills (agent_id, skill_id) VALUES (?, ?)'
        );
        linkSkill.run('default-assistant', 'skill-calc');
        linkSkill.run('default-assistant', 'skill-time');
        linkSkill.run('default-assistant', 'skill-project-note');
    }
}

seedDefaults();

export function getSetting(key: string, fallback = ''): string {
    const row = db.query('SELECT value FROM settings WHERE key = ?').get(key) as
        | { value: string }
        | null;
    return row?.value ?? fallback;
}

export function setSetting(key: string, value: string): void {
    const now = new Date().toISOString();
    db.prepare(
        `INSERT INTO settings (key, value, updated_at)
         VALUES (?, ?, ?)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at`
    ).run(key, value, now);
}
