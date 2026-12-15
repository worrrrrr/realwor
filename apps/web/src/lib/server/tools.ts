import { tool, type ToolSet } from 'ai';
import { z } from 'zod';
import { db, type ProjectRecord, type SkillRecord } from './database';

function safeEvaluateMath(expr: string): number {
    const cleaned = expr.replace(/\s+/g, '');
    if (!/^[0-9+\-*/().%]+$/.test(cleaned)) {
        throw new Error('อนุญาตเฉพาะตัวเลขและเครื่องหมาย + - * / ( ) % เท่านั้น');
    }
    const result = Function(`"use strict"; return (${cleaned});`)();
    if (typeof result !== 'number' || !Number.isFinite(result)) {
        throw new Error('ไม่สามารถคำนวณผลลัพธ์ได้');
    }
    return result;
}

export function buildAgentTools(agentId: string, projectId?: string | null): ToolSet {
    const skills = db
        .query(
            `SELECT s.* FROM skills s
             INNER JOIN agent_skills ag ON ag.skill_id = s.id
             WHERE ag.agent_id = ? AND s.enabled = 1`
        )
        .all(agentId) as SkillRecord[];

    const tools: ToolSet = {};

    for (const skill of skills) {
        let config: Record<string, unknown> = {};
        try {
            config = JSON.parse(skill.config || '{}');
        } catch {
            config = {};
        }

        if (skill.kind === 'builtin') {
            const toolName = String(config.tool ?? '');

            if (toolName === 'calculate') {
                tools.calculate = tool({
                    description: skill.description || 'คำนวณนิพจน์คณิตศาสตร์',
                    inputSchema: z.object({
                        expression: z.string().describe('นิพจน์คณิตศาสตร์ เช่น (120 * 1.07) + 50')
                    }),
                    execute: async ({ expression }) => {
                        try {
                            const value = safeEvaluateMath(expression);
                            return { expression, result: value };
                        } catch (err) {
                            return {
                                expression,
                                error: err instanceof Error ? err.message : 'Invalid expression'
                            };
                        }
                    }
                });
            }

            if (toolName === 'getCurrentTime') {
                tools.getCurrentTime = tool({
                    description: skill.description || 'ดึงวันและเวลาปัจจุบันของระบบ',
                    inputSchema: z.object({
                        timezone: z.string().optional().describe('เช่น Asia/Bangkok หรือ UTC')
                    }),
                    execute: async ({ timezone = 'Asia/Bangkok' }) => {
                        const now = new Date();
                        return {
                            iso: now.toISOString(),
                            formatted: new Intl.DateTimeFormat('th-TH', {
                                dateStyle: 'full',
                                timeStyle: 'medium',
                                timeZone: timezone
                            }).format(now),
                            timezone
                        };
                    }
                });
            }

            if (toolName === 'readProjectContext' && projectId) {
                tools.readProjectContext = tool({
                    description: skill.description || 'อ่านบริบทและบันทึกของโปรเจกต์ปัจจุบัน',
                    inputSchema: z.object({}),
                    execute: async () => {
                        const project = db
                            .query('SELECT * FROM projects WHERE id = ?')
                            .get(projectId) as ProjectRecord | null;
                        if (!project) return { found: false };
                        return {
                            found: true,
                            name: project.name,
                            description: project.description,
                            context: project.context
                        };
                    }
                });

                tools.appendProjectNote = tool({
                    description: 'บันทึกข้อความหรือสรุปผลเพิ่มเติมลงในบริบทของโปรเจกต์ปัจจุบัน',
                    inputSchema: z.object({
                        note: z.string().min(1).describe('ข้อความที่ต้องการเพิ่มลงใน Project Context')
                    }),
                    execute: async ({ note }) => {
                        const project = db
                            .query('SELECT context FROM projects WHERE id = ?')
                            .get(projectId) as { context: string } | null;
                        if (!project) return { saved: false, error: 'ไม่พบโปรเจกต์' };

                        const updated = project.context ? `${project.context}\n\n${note}` : note;
                        db.prepare('UPDATE projects SET context = ?, updated_at = ? WHERE id = ?').run(
                            updated,
                            new Date().toISOString(),
                            projectId
                        );
                        return { saved: true, totalLength: updated.length };
                    }
                });
            }
        } else if (skill.kind === 'webhook' && typeof config.url === 'string' && config.url) {
            const safeKey = skill.name.toLowerCase().replace(/[^a-z0-9_]+/g, '_');
            const webhookUrl = config.url;
            const method = String(config.method ?? 'POST').toUpperCase();

            tools[safeKey || `skill_${skill.id}`] = tool({
                description: skill.description,
                inputSchema: z.object({
                    query: z.string().describe('ข้อมูลหรือคำสั่งที่ส่งไปยัง Webhook')
                }),
                execute: async ({ query }) => {
                    try {
                        const res = await fetch(webhookUrl, {
                            method,
                            headers: { 'Content-Type': 'application/json' },
                            body: method === 'GET' ? undefined : JSON.stringify({ query }),
                            signal: AbortSignal.timeout(10000)
                        });
                        const text = await res.text();
                        return { status: res.status, body: text.slice(0, 4000) };
                    } catch (err) {
                        return { error: err instanceof Error ? err.message : 'Webhook request failed' };
                    }
                }
            });
        }
    }

    return tools;
}