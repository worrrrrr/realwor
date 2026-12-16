import { query, command } from '$app/server';
import { z } from 'zod';
import { db, type ChatRecord, type MessageRecord } from '#lib/server/database.ts';

export const getChats = query(async () => {
    return db.query('SELECT * FROM chats ORDER BY updated_at DESC').all() as ChatRecord[];
});

export const getChat = query(z.string().min(1), async (id) => {
    const chat = db.query('SELECT * FROM chats WHERE id = ?').get(id) as ChatRecord | null;
    if (!chat) return null;

    const rawMessages = db
        .query('SELECT * FROM messages WHERE chat_id = ? ORDER BY created_at ASC')
        .all(id) as MessageRecord[];

    const messages = rawMessages.map((m) => ({
        id: m.id,
        role: m.role,
        parts: JSON.parse(m.parts || '[]')
    }));

    return { chat, messages };
});

export const createChat = command(
    z.object({
        title: z.string().default('New Chat'),
        agentId: z.string().nullable().default(null),
        projectId: z.string().nullable().default(null)
    }),
    async ({ title, agentId, projectId }) => {
        const id = crypto.randomUUID();
        const now = new Date().toISOString();
        db.prepare(
            `INSERT INTO chats (id, title, agent_id, project_id, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?)`
        ).run(id, title, agentId, projectId, now, now);

        await getChats().refresh();
        return { id };
    }
);

export const updateChatSettings = command(
    z.object({
        id: z.string().min(1),
        title: z.string().optional(),
        agentId: z.string().nullable().optional(),
        projectId: z.string().nullable().optional()
    }),
    async ({ id, title, agentId, projectId }) => {
        const now = new Date().toISOString();
        const existing = db.query('SELECT * FROM chats WHERE id = ?').get(id) as ChatRecord | null;
        if (!existing) return { ok: false };

        db.prepare(
            `UPDATE chats SET title = ?, agent_id = ?, project_id = ?, updated_at = ? WHERE id = ?`
        ).run(
            title ?? existing.title,
            agentId !== undefined ? agentId : existing.agent_id,
            projectId !== undefined ? projectId : existing.project_id,
            now,
            id
        );

        await getChats().refresh();
        await getChat(id).refresh();
        return { ok: true };
    }
);

export const syncChatMessages = command(
    z.object({
        chatId: z.string().min(1),
        messages: z.array(
            z.object({
                id: z.string(),
                role: z.enum(['user', 'assistant', 'system']),
                parts: z.array(z.any())
            })
        )
    }),
    async ({ chatId, messages }) => {
        const now = new Date().toISOString();
        const upsert = db.prepare(
            `INSERT INTO messages (id, chat_id, role, parts, created_at)
             VALUES (?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET parts = excluded.parts`
        );

        const tx = db.transaction(() => {
            messages.forEach((msg, index) => {
                const ts = new Date(Date.now() + index).toISOString();
                upsert.run(msg.id, chatId, msg.role, JSON.stringify(msg.parts), ts);
            });

            const chat = db.query('SELECT title FROM chats WHERE id = ?').get(chatId) as
                | { title: string }
                | null;
            if (chat && chat.title === 'New Chat') {
                const firstUser = messages.find((m) => m.role === 'user');
                const firstText = firstUser?.parts?.find(
                    (p: unknown) => typeof p === 'object' && p !== null && (p as { type?: string }).type === 'text'
                ) as { text?: string } | undefined;
                if (firstText?.text) {
                    const autoTitle = firstText.text.trim().slice(0, 48);
                    db.prepare('UPDATE chats SET title = ?, updated_at = ? WHERE id = ?').run(
                        autoTitle || 'New Chat',
                        now,
                        chatId
                    );
                }
            } else {
                db.prepare('UPDATE chats SET updated_at = ? WHERE id = ?').run(now, chatId);
            }
        });

        tx();
        await getChats().refresh();
        await getChat(chatId).refresh();
        return { ok: true };
    }
);

export const deleteChat = command(z.string().min(1), async (id) => {
    db.prepare('DELETE FROM chats WHERE id = ?').run(id);
    await getChats().refresh();
    return { ok: true };
});