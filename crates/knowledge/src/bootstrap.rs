use crate::error::Result;
use crate::model::{Category, Note, NoteId};
use crate::store::KnowledgeBase;

/// One embedded starter note.
#[derive(Debug, Clone, Copy)]
pub struct EmbeddedNote {
    pub category: Category,
    pub slug: &'static str,
    pub markdown: &'static str,
}

/// Detailed starter library embedded in the crate binary.
pub const DEFAULT_NOTES: &[EmbeddedNote] = &[
    EmbeddedNote {
        category: Category::Prompt,
        slug: "deep-research-analyst",
        markdown: include_str!("../content/prompts/deep-research-analyst.md"),
    },
    EmbeddedNote {
        category: Category::Prompt,
        slug: "principal-code-reviewer",
        markdown: include_str!("../content/prompts/principal-code-reviewer.md"),
    },
    EmbeddedNote {
        category: Category::Prompt,
        slug: "thai-technical-writer",
        markdown: include_str!("../content/prompts/thai-technical-writer.md"),
    },
    EmbeddedNote {
        category: Category::Agent,
        slug: "knowledge-orchestrator",
        markdown: include_str!("../content/agents/knowledge-orchestrator.md"),
    },
    EmbeddedNote {
        category: Category::Agent,
        slug: "research-agent",
        markdown: include_str!("../content/agents/research-agent.md"),
    },
    EmbeddedNote {
        category: Category::Skill,
        slug: "second-brain-curation",
        markdown: include_str!("../content/skills/second-brain-curation.md"),
    },
    EmbeddedNote {
        category: Category::Skill,
        slug: "prompt-engineering",
        markdown: include_str!("../content/skills/prompt-engineering.md"),
    },
    EmbeddedNote {
        category: Category::Tool,
        slug: "knowledge-search",
        markdown: include_str!("../content/tools/knowledge-search.md"),
    },
    EmbeddedNote {
        category: Category::Tool,
        slug: "calculator",
        markdown: include_str!("../content/tools/calculator.md"),
    },
];

const PROMPT_TEMPLATE: &str = include_str!("../content/templates/prompt.md");
const AGENT_TEMPLATE: &str = include_str!("../content/templates/agent.md");
const SKILL_TEMPLATE: &str = include_str!("../content/templates/skill.md");
const TOOL_TEMPLATE: &str = include_str!("../content/templates/tool.md");

/// Return the embedded starter notes.
pub fn embedded_notes() -> &'static [EmbeddedNote] {
    DEFAULT_NOTES
}

/// Return the detailed Markdown template for a category.
pub fn template_for(category: Category) -> &'static str {
    match category {
        Category::Prompt => PROMPT_TEMPLATE,
        Category::Agent => AGENT_TEMPLATE,
        Category::Skill => SKILL_TEMPLATE,
        Category::Tool => TOOL_TEMPLATE,
    }
}

/// Result of installing embedded starter notes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SeedReport {
    pub written: Vec<NoteId>,
    pub skipped: Vec<NoteId>,
}

/// Install the embedded starter library into a knowledge base.
///
/// Existing notes are skipped unless `overwrite` is true.
pub fn install_defaults(kb: &KnowledgeBase, overwrite: bool) -> Result<SeedReport> {
    let mut report = SeedReport::default();
    for embedded in DEFAULT_NOTES {
        let id = NoteId::new(embedded.category, embedded.slug);
        if !overwrite && kb.exists(embedded.category, embedded.slug)? {
            report.skipped.push(id);
            continue;
        }
        let mut note = Note::parse(embedded.category, embedded.slug, embedded.markdown)?;
        let path = kb.put(&note)?;
        note.path = Some(path);
        report.written.push(id);
    }
    Ok(report)
}
