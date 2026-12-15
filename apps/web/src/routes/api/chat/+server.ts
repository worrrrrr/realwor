import { createAgentUIStreamResponse, type UIMessage } from 'ai';
import { createWorkspaceAgent } from '#lib/server/agent.ts';
import type { RequestHandler } from './$types';

export const POST: RequestHandler = async ({ request }) => {
    const body = (await request.json()) as {
        messages: UIMessage[];
        agentId?: string | null;
        projectId?: string | null;
        model?: string | null;
    };

    const { agent } = createWorkspaceAgent({
        agentId: body.agentId,
        projectId: body.projectId,
        modelOverride: body.model
    });

    return createAgentUIStreamResponse({
        agent,
        uiMessages: body.messages,
        abortSignal: request.signal
    });
};