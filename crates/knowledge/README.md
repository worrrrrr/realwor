# knowledge

Second Brain แบบ local-first สำหรับเก็บ **prompts**, **agents**, **skills** และ **tools** เป็นไฟล์ Markdown รายละเอียดสูง `.md` พร้อม frontmatter ที่อ่านและ diff ได้ด้วยมนุษย์ ไม่มี dependency ภายนอก

## โครงสร้าง

```text
brain/
  prompts/<slug>.md
  agents/<slug>.md
  skills/<slug>.md
  tools/<slug>.md
```

ทุก note มี frontmatter มาตรฐาน: `title`, `description`, `tags`, `status`, `version`, `author`, `model`, `tools`, `skills`, `created`, `updated` และรองรับ custom fields ใน `extra` (เช่น `temperature`, `max_steps`, `output_format`)

## ความสามารถ

- **Note model** — parse/render Markdown + frontmatter, รักษา body เดิมทุกไบต์ (รองรับภาษาไทย, code fence, ตาราง)
- **Markdown intelligence** — outline/headings, wiki links `[[...]]`, Markdown links, inline `#tags`, word/char/reading stats
- **KnowledgeBase store** — `put`, `create`, `get`, `get_str`, `update`, `delete`, `list`, `list_all`, `load_all`
- **Full-text search** — `SearchQuery` รองรับ `category:`, `tag:`, `status:`, `"phrase"`, `-exclude`, AND terms, จัดอันดับตาม field weight, snippet, pagination
- **Second Brain links** — `backlinks`, `unresolved_links`
- **Quality** — `Note::validate`, `KnowledgeBase::validate_all` ตรวจ frontmatter เนื้อหาสั้น/ไม่มี description/tags
- **Import** — `import_dir` นำเข้าไฟล์ `.md` แบบ recursive พร้อมอนุมานหมวดและกันชื่อชน
- **Stats** — `stats()` สรุปจำนวน note/คำ/ตัวอักษร/แท็ก/สถานะ
- **Starter library** — `install_defaults()` ติดตั้ง 9 note รายละเอียดสูง (3 prompts, 2 agents, 2 skills, 2 tools) และ `template_for()` คืน template ต่อหมวด

## ตัวอย่างการใช้งาน

```rust
use knowledge::{install_defaults, Category, Frontmatter, KnowledgeBase, Note, Status};

fn main() -> knowledge::Result<()> {
    let kb = KnowledgeBase::open("./brain")?;
    install_defaults(&kb, false)?;

    let fm = Frontmatter::new("Release Checklist")
        .with_description("ขั้นตอนตรวจสอบก่อนปล่อยซอฟต์แวร์")
        .with_tags(["release", "checklist"])
        .with_status(Status::Active)
        .with_version("1.0.0")
        .with_tools(["knowledge_search"]);

    let note = Note::from_parts(
        Category::Prompt,
        "release-checklist",
        fm,
        "# Release Checklist\n\n1. รัน test ทั้งหมด\n2. ตรวจ changelog\n3. ตรวจ tag และ version\n",
    );
    kb.put(&note)?;

    let results = kb.search("category:prompt tag:release checklist")?;
    for hit in results.hits {
        println!("{:.2} {} ({})", hit.score, hit.title, hit.id);
    }

    let backlinks = kb.backlinks(&"prompts/deep-research-analyst".parse()?)?;
    println!("backlinks: {}", backlinks.len());
    Ok(())
}
```

## Starter content

| หมวด | slug | รายละเอียด |
| --- | --- | --- |
| prompts | `deep-research-analyst` | วิจัยเชิงลึก + ระดับความมั่นใจ + แหล่งอ้างอิง |
| prompts | `principal-code-reviewer` | รีวิวโค้ดระดับ principal + severity + หลักฐาน |
| prompts | `thai-technical-writer` | เขียนเอกสารเทคนิคภาษาไทย |
| agents | `knowledge-orchestrator` | วางแผน เลือก asset และตรวจคุณภาพ |
| agents | `research-agent` | วิจัยหลายรอบ + JSON contracts + write-back |
| skills | `second-brain-curation` | มาตรฐานการเก็บ note ละเอียดสูง |
| skills | `prompt-engineering` | ออกแบบ/ทดสอบ prompt |
| tools | `knowledge-search` | สัญญาเครื่องมือค้นหา + filter syntax |
| tools | `calculator` | สัญญาเครื่องมือคำนวณ |

## การทดสอบ

```bash
cargo test -p knowledge
```
