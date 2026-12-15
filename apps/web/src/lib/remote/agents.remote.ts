import { query, command } from '$app/server';
import { z } from 'zod';
import { db } from '#lib/server/database';
import type { AgentRecord, AgentWithSkills } from '#lib/types';

export type { AgentWithSkills };

export const getAgents = query(async (): Promise<AgentWithSkills[]> => {
    const agents = db.query('SELECT * FROM agents ORDER BY created_at ASC').all() as AgentRecord[];
    const links = db.query('SELECT agent_id, skill_id FROM agent_skills').all() as Array<{
        agent_id: string;
        skill_id: string;
    }>;

    return agents.map((a) => ({
        ...a,
        skillIds: links.filter((l) => l.agent_id === a.id).map((l) => l.skill_id)
    }));
});

export const getAgent = query(z.string().min(1), async (id): Promise<AgentWithSkills | null> => {
    const agent = db.query('SELECT * FROM agents WHERE id = ?').get(id) as AgentRecord | null;
    if (!agent) return null;

    const links = db
        .query('SELECT skill_id FROM agent_skills WHERE agent_id = ?')
        .all(id) as Array<{ skill_id: string }>;

    return {
        ...agent,
        skillIds: links.map((l) => l.skill_id)
    };
});

const SaveAgentSchema = z.object({
    id: z.string().optional(),
    name: z.string().min(1, 'กรุณาระบุชื่อ Agent'),
    description: z.string().default(''),
    instructions: z.string().min(1, 'กรุณาระบุ System Instructions'),
    model: z.string().min(1, 'กรุณาเลือกโมเดล'),
    temperature: z.number().min(0).max(2).default(0.7),
    max_steps: z.number().int().min(1).max(30).default(10),
    skillIds: z.array(z.string()).default([])
});

export const saveAgent = command(SaveAgentSchema, async (input) => {
    const id = input.id?.trim() || crypto.randomUUID();
    const now = new Date().toISOString();
    const exists = db.query('SELECT id FROM agents WHERE id = ?').get(id);

    if (exists) {
        db.prepare(
            `UPDATE agents
             SET name = ?, description = ?, instructions = ?, model = ?, temperature = ?, max_steps = ?, updated_at = ?
             WHERE id = ?`
        ).run(
            input.name,
            input.description,
            input.instructions,
            input.model,
            input.temperature,
            input.max_steps,
            now,
            id
        );
    } else {
        db.prepare(
            `INSERT INTO agents (id, name, description, instructions, model, temperature, max_steps, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)`
        ).run(
            id,
            input.name,
            input.description,
            input.instructions,
            input.model,
            input.temperature,
            input.max_steps,
            now,
            now
        );
    }

    db.prepare('DELETE FROM agent_skills WHERE agent_id = ?').run(id);
    const insertLink = db.prepare('INSERT OR IGNORE INTO agent_skills (agent_id, skill_id) VALUES (?, ?)');
    for (const skillId of input.skillIds) {
        insertLink.run(id, skillId);
    }

    await getAgents().refresh();
    await getAgent(id).refresh();
    return { id };
});

export const deleteAgent = command(z.string().min(1), async (id) => {
    db.prepare('DELETE FROM agents WHERE id = ?').run(id);
    await getAgents().refresh();
    return { ok: true };
});