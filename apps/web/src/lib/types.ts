import type { AgentRecord } from './server/database';

export type { AgentRecord };

/** Agent row plus the ids of skills attached through `agent_skills`. */
export type AgentWithSkills = AgentRecord & {
    skillIds: string[];
};

export type TraceStatus = 'running' | 'success' | 'error' | 'info';
export type TraceKind = 'tool' | 'reasoning' | 'status';

/** One item in an agent execution trace. */
export interface TraceStep {
    id?: string;
    kind?: TraceKind;
    title: string;
    subtitle?: string;
    status?: TraceStatus;
    input?: unknown;
    output?: unknown;
    error?: string;
}
