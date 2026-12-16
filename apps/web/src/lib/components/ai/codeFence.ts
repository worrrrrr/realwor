export interface CodeFenceSegment {
    type: 'text' | 'code';
    text: string;
    language?: string;
}

/** Split text into ordinary text and fenced ```language code blocks. */
export function splitCodeFences(input: string): CodeFenceSegment[] {
    const segments: CodeFenceSegment[] = [];
    const pattern = /```([^\n`]*)\n([\s\S]*?)```/g;
    let lastIndex = 0;
    let match: RegExpExecArray | null;

    while ((match = pattern.exec(input)) !== null) {
        if (match.index > lastIndex) {
            segments.push({ type: 'text', text: input.slice(lastIndex, match.index) });
        }
        segments.push({
            type: 'code',
            text: (match[2] ?? '').replace(/\n$/, ''),
            language: (match[1] ?? '').trim() || undefined
        });
        lastIndex = pattern.lastIndex;
    }

    if (lastIndex < input.length) {
        segments.push({ type: 'text', text: input.slice(lastIndex) });
    }
    return segments;
}
