import { query, command } from '$app/server';
import { z } from 'zod';
import { db, type ProjectRecord } from '#lib/server/database.ts';
import { createWorkspaceAgent } from '#lib/server/agent.ts';

export const getProjects = query(async () => {
    return db.query('SELECT * FROM projects ORDER BY updated_at DESC').all() as ProjectRecord[];
});

export const getProject = query(z.string().min(1), async (id) => {
    return (db.query('SELECT * FROM projects WHERE id = ?').get(id) as ProjectRecord | null) ?? null;
});

const SaveProjectSchema = z.object({
    id: z.string().optional(),
    name: z.string().min(1, 'กรุณาระบุชื่อโปรเจกต์'),
    description: z.string().default(''),
    context: z.string().default(''),
    default_agent_id: z.string().nullable().default(null)
});

export const saveProject = command(SaveProjectSchema, async (input) => {
    const id = input.id?.trim() || crypto.randomUUID();
    const now = new Date().toISOString();
    const exists = db.query('SELECT id FROM projects WHERE id = ?').get(id);

    if (exists) {
        db.prepare(
            `UPDATE projects
             SET name = ?, description = ?, context = ?, default_agent_id = ?, updated_at = ?
             WHERE id = ?`
        ).run(input.name, input.description, input.context, input.default_agent_id, now, id);
    } else {
        db.prepare(
            `INSERT INTO projects (id, name, description, context, default_agent_id, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)`
        ).run(id, input.name, input.description, input.context, input.default_agent_id, now, now);
    }

    await getProjects().refresh();
    await getProject(id).refresh();
    return { id };
});

export const deleteProject = command(z.string().min(1), async (id) => {
    db.prepare('DELETE FROM projects WHERE id = ?').run(id);
    await getProjects().refresh();
    return { ok: true };
});

export const runProjectAgentTask = command(
    z.object({
        projectId: z.string().min(1),
        agentId: z.string().nullable().optional(),
        prompt: z.string().min(1)
    }),
    async ({ projectId, agentId, prompt }) => {
        const project = db.query('SELECT * FROM projects WHERE id = ?').get(projectId) as ProjectRecord | null;
        const { agent, modelName } = createWorkspaceAgent({
            agentId: agentId ?? project?.default_agent_id,
            projectId
        });

        const result = await agent.generate({ prompt });
        await getProject(projectId).refresh();

        return {
            model: modelName,
            text: result.text,
            stepCount: result.steps.length
        };
    }
);