import { query, command } from '$app/server';
import { z } from 'zod';
import { db, type SkillRecord } from '#lib/server/database.ts';

export const getSkills = query(async () => {
    return db.query('SELECT * FROM skills ORDER BY created_at DESC').all() as SkillRecord[];
});

export const getSkill = query(z.string().min(1), async (id) => {
    return (db.query('SELECT * FROM skills WHERE id = ?').get(id) as SkillRecord | null) ?? null;
});

const SaveSkillSchema = z.object({
    id: z.string().optional(),
    name: z.string().min(1, 'กรุณาระบุชื่อ Skill'),
    description: z.string().min(1, 'กรุณาระบุคำอธิบาย'),
    kind: z.enum(['builtin', 'webhook', 'prompt']).default('prompt'),
    config: z.string().default('{}'),
    enabled: z.boolean().default(true)
});

export const saveSkill = command(SaveSkillSchema, async (input) => {
    const id = input.id?.trim() || crypto.randomUUID();
    const now = new Date().toISOString();
    const exists = db.query('SELECT id FROM skills WHERE id = ?').get(id);

    if (exists) {
        db.prepare(
            `UPDATE skills SET name = ?, description = ?, kind = ?, config = ?, enabled = ? WHERE id = ?`
        ).run(input.name, input.description, input.kind, input.config, input.enabled ? 1 : 0, id);
    } else {
        db.prepare(
            `INSERT INTO skills (id, name, description, kind, config, enabled, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)`
        ).run(id, input.name, input.description, input.kind, input.config, input.enabled ? 1 : 0, now);
    }

    await getSkills().refresh();
    await getSkill(id).refresh();
    return { id };
});

export const toggleSkill = command(
    z.object({ id: z.string().min(1), enabled: z.boolean() }),
    async ({ id, enabled }) => {
        db.prepare('UPDATE skills SET enabled = ? WHERE id = ?').run(enabled ? 1 : 0, id);
        await getSkills().refresh();
        await getSkill(id).refresh();
        return { ok: true };
    }
);

export const deleteSkill = command(z.string().min(1), async (id) => {
    db.prepare('DELETE FROM skills WHERE id = ?').run(id);
    await getSkills().refresh();
    return { ok: true };
});