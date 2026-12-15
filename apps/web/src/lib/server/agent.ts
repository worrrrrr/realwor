import { ToolLoopAgent, isStepCount } from 'ai';
import { createOllama } from 'ai-sdk-ollama';
import { db, getSetting, type AgentRecord, type ProjectRecord, type SkillRecord } from './database';
import { buildAgentTools } from './tools';

export interface CreateAgentOptions {
    agentId?: string | null;
    projectId?: string | null;
    modelOverride?: string | null;
}

export function createWorkspaceAgent(options: CreateAgentOptions = {}) {
    const baseURL = getSetting('ollama_base_url', 'http://127.0.0.1:11434');
    const defaultModel = getSetting('default_model', 'qwen2.5');

    let agentRecord = options.agentId
        ? (db.query('SELECT * FROM agents WHERE id = ?').get(options.agentId) as AgentRecord | null)
        : null;

    if (!agentRecord) {
        agentRecord = db
            .query('SELECT * FROM agents ORDER BY created_at ASC LIMIT 1')
            .get() as AgentRecord | null;
    }

    if (!agentRecord) {
        throw new Error('ไม่พบข้อมูล AI Agent ในฐานข้อมูล');
    }

    const modelName = options.modelOverride?.trim() || agentRecord.model || defaultModel;
    const ollama = createOllama({ baseURL });

    let instructions = agentRecord.instructions;

    // เพิ่ม prompt skills ที่เปิดใช้งาน
    const promptSkills = db
        .query(
            `SELECT s.* FROM skills s
             INNER JOIN agent_skills ag ON ag.skill_id = s.id
             WHERE ag.agent_id = ? AND s.enabled = 1 AND s.kind = 'prompt'`
        )
        .all(agentRecord.id) as SkillRecord[];

    if (promptSkills.length > 0) {
        const extraRules = promptSkills
            .map((s) => {
                try {
                    const cfg = JSON.parse(s.config || '{}');
                    return `### Skill: ${s.name}\n${cfg.prompt || s.description}`;
                } catch {
                    return `### Skill: ${s.name}\n${s.description}`;
                }
            })
            .join('\n\n');
        instructions = `${instructions}\n\n${extraRules}`;
    }

    if (options.projectId) {
        const project = db
            .query('SELECT * FROM projects WHERE id = ?')
            .get(options.projectId) as ProjectRecord | null;
        if (project) {
            instructions = `${instructions}\n\n## Active Project Context\n- Name: ${project.name}\n- Description: ${project.description}\n- Notes:\n${project.context || '(empty)'}`;
        }
    }

    const tools = buildAgentTools(agentRecord.id, options.projectId);

    const agent = new ToolLoopAgent({
        model: ollama(modelName),
        instructions,
        tools,
        temperature: agentRecord.temperature,
        stopWhen: isStepCount(agentRecord.max_steps || 10)
    });

    return {
        agent,
        agentRecord,
        modelName
    };
}