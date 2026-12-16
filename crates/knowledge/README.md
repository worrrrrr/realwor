# `realwor-knowledge` (`knowledge`)

ฐานความรู้แบบออฟไลน์ของ Realwor — **Markdown Vault เป็น source of truth**,
SQLite FTS5 เป็นดัชนีค้นหา, `data/entries.tsv` เป็น generated export และ
`data/events.jsonl` เป็น audit log เท่านั้น

> ปรับโครงสร้างล่าสุด: vault ถูก **ลบและทำใหม่เป็นงานวิจัยต่อ domain**
> 1 เอกสารต่อ 1 domain (9 เอกสาร) แทนการแยกเป็น 142 entries ย่อย

## 1. Vault layout — one research document per domain

```text
crates/knowledge/
  vault/
    empirical-science/empirical-science-research.md
    formal-science/formal-science-research.md
    computing/computing-research.md
    symbolic-systems/symbolic-systems-research.md
    cognitive-learning/cognitive-learning-research.md
    meta-epistemology/meta-epistemology-research.md
    humanities-history/humanities-history-research.md
    applied-tools/applied-tools-research.md
    ai-operations/ai-operations-research.md
  data/
    index.sqlite              # generated FTS5 index (auto-rebuild)
    entries.tsv               # generated 19-column export (9 lines)
    events.jsonl              # audit log only
  PROMPTING_GUIDE.md          # ai-operations cookbook
  TODO_PROVENANCE.md          # provenance checklist
  TODO_EPISTEMIC.md           # taxonomy/epistemic decisions
  DECISIONS.md                # ambiguity/back-compat decisions
```

ทุกเอกสารมี frontmatter เหมือนกัน:

```markdown
---
id: "empirical-science-research"
category: "empirical-science"
domain: "empirical-science"
entry_type: "domain-overview"
title_th: "งานวิจัยรวม: วิทยาศาสตร์เชิงประจักษ์"
title_en: "Research Synthesis: Empirical Science"
aliases: ["empirical-science", "Empirical Science", "วิทยาศาสตร์เชิงประจักษ์"]
tags: ["research", "domain-overview", "empirical-science", "synthesis"]
epistemic: empirical
confidence: medium
source: "curated:realwor-session"
last_reviewed: "2026-12-16"
related_ids: ["formal-science-research", "computing-research"]
contradicts: []
version: 1
---
```

`id` ต้องตรงกับชื่อไฟล์ และ `category` ต้องตรงกับชื่อโฟลเดอร์ (ตอนนี้
`category` = `domain` = ชื่อโฟลเดอร์)

### Research-style body

แต่ละเอกสารมี 4 top-level sections ตาม schema (`Summary (TH)`, `Summary (EN)`,
`Body (TH)`, `Body (EN)`) และภายใน Body จัดเป็นโครงสร้างวิจัย:

1. บทคัดย่อ / Abstract
2. คำถามวิจัยและขอบเขต
3. ระเบียบวิธีและสถานะทางญาณวิทยา
4. ผลการสังเคราะห์ตามหัวข้อ (`####` ต่อหัวข้อ)
5. การอภิปรายและข้อถกเถียง
6. การนำไปใช้
7. ข้อจำกัด ความไม่แน่นอน และคำถามที่ยังเปิดอยู่
8. สรุป
9. แหล่งอ้างอิงและที่มา

หัวข้อย่อยใช้ `####` (ไม่ใช้ `##` เพราะ `##` สงวนไว้ให้ four top-level sections
ของ parser) เนื้อหาแต่ละหัวข้อเก็บทั้งภาษาไทยและอังกฤษ

## 2. Domain + epistemic + entry_type taxonomy

`domain` (9): `empirical-science` | `formal-science` | `computing` |
`symbolic-systems` | `cognitive-learning` | `meta-epistemology` |
`humanities-history` | `applied-tools` | `ai-operations`

`entry_type` (8): `concept` | `method` | `system` | `history` | `claim` |
`glossary` | `reference` | `domain-overview`

`epistemic`: `empirical` | `formal` | `symbolic` — ปัจจุบัน 9 เอกสารใช้
`empirical` 7, `formal` 1 (`formal-science`), `symbolic` 1
(`symbolic-systems`) รายละเอียดอยู่ใน [`TODO_EPISTEMIC.md`](TODO_EPISTEMIC.md)

เอกสาร symbolic ต้องมีข้อความ not-an-empirical-causation; lint ตรวจให้

## 3. Build workflow

```bash
# rebuild data/index.sqlite (FTS5) + generated data/entries.tsv from vault
realwor knowledge build

# search/lint/history auto-rebuild the index when it is missing or stale
realwor knowledge physics
realwor knowledge "ฟิสิกส์ควอนตัม"
```

- `vault/` = source of truth (9 research documents)
- `data/index.sqlite` = SQLite FTS5 index (`entries` + `entries_fts`)
- `data/entries.tsv` = generated 19-column export (9 lines) —
  **fields are single-line**: backslash, newline, carriage return and tab are
  escaped and unescaped by `escape_tsv_field`/`unescape_tsv_field`
- `data/events.jsonl` = audit log only; content authority always comes from the
  generated export/vault. Events are never replayed into content.
- `--data-dir <dir>` selects a vault root containing `vault/` + `data/`.
  Legacy directories containing only `entries.tsv`/`events.jsonl` still work.

## 4. Adding or editing knowledge

1. แก้เอกสารวิจัยของ domain ที่เกี่ยวข้อง (`vault/<domain>/<domain>-research.md`)
   หรือเพิ่มหัวข้อใหม่ด้วย `#### <ชื่อหัวข้อ>` ในส่วน “ผลการสังเคราะห์ตามหัวข้อ”
2. เขียนทั้งภาษาไทยและอังกฤษ: ข้อสังเกต กลไก หลักฐาน ข้อจำกัด และแหล่งอ้างอิง
   อย่าแยกเป็นไฟล์ย่อยต่อหัวข้ออีก — เป้าหมายคือเอกสารวิจัยที่อ่านต่อเนื่องได้
3. อัปเดต `summary_th`/`summary_en` ถ้าบทสรุปของเอกสารเปลี่ยน และอัปเดต
   frontmatter (`last_reviewed`, `version`, `related_ids`) ตามจริง
4. ใส่แหล่งที่มาของหัวข้อใหม่ในส่วน References และถ้ายังตรวจไม่ได้
   ให้บันทึกใน [`TODO_PROVENANCE.md`](TODO_PROVENANCE.md)
5. รัน `realwor knowledge build` และ `realwor knowledge lint`

## 5. Search: Thai-aware + FTS5 + BM25F

- SQLite FTS5 returns candidate ids (English tokens + Thai character bigrams
  encoded as ASCII tokens); final ranking is BM25F over the filtered vault.
- BM25: `k1 = 1.2`, `b = 0.75`; title ×3, aliases ×2, tags ×2, summary ×1,
  body ×0.5.
- Thai: character bigrams, not bytes. A query matches when at least **80%** of
  its distinct bigrams occur; substring fallback handles zero-hit queries.
- English: lower-case alphanumeric tokens.
- Because the corpus is now nine long documents, `quantum` ranks
  `meta-epistemology-research` first (it contains the quantum/no-signaling
  discussion); `physics` ranks `empirical-science-research` first. Use
  `--domain`/`--category` to narrow the result.
- `--limit N` default 10; `--min-score F` default 0.0.

## 6. Audit log design

- `vault/` is authoritative; `events.jsonl` records what changed and when.
- A mutation appends an event; `reconcile` rewrites events as one `reconcile`
  snapshot from current content. If events disagree with content, content wins.
- API: `KnowledgeBase::history(id)`, `snapshot_at(ts)`, `events()`,
  `reconcile()`. CLI: `history <id>`, `reconcile`.

## 7. Epistemic + provenance

- `knowledge` domain research docs use `source: curated:realwor-session` and
  `confidence: medium` (project/session synthesis). Their inherited topic
  sources are listed in each document's References section; no URL/arXiv/ISBN
  was invented.
- Unverified underlying topics are tracked in
  [`TODO_PROVENANCE.md`](TODO_PROVENANCE.md).
- Symbolic research carries the explicit not-an-empirical-causation note;
  confidence means internal consistency, not empirical truth.
- `last_reviewed` is ISO `YYYY-MM-DD`; lint flags stale empirical/formal docs
  older than 180 days.

## 8. Duplicate / contradiction / lint

- Normalize titles + aliases (lower-case, trim, Thai combining marks stripped).
- Duplicate rule: exact, Thai bigram Jaccard ≥ 0.85, or EN Levenshtein ≤ 2 with
  same first character. Research documents must not share generic aliases
  (for example “research synthesis” was removed from all nine).
- `contradicts` is checked for symmetry; lint also validates `domain`,
  `entry_type`, and symbolic note coverage.
- Current lint status: clean.

## 9. AI operations + prompting guide

All 13 operational topics (outcome-first prompting, context/why, verification
gates, bounded authority, evaluation awareness, effort/settings, few-shot/XML,
conflict/redundancy, reproducibility/locks, sandbagging/reward hacking,
neuralese/auditability and Thai search/BM25) live inside
`vault/ai-operations/ai-operations-research.md`. That document is a practical
handbook with a 6-step operating loop, four worked labs (bug fix, research
document build, Thai search measurement, bounded file replacement), weak-vs-
strong prompt comparisons, copy-paste templates and exercises with pass
criteria. See
[`PROMPTING_GUIDE.md`](PROMPTING_GUIDE.md) for the cookbook and parallel-agent
rules.

## 10. Semantic stub

- `search_semantic(query, limit)` returns `Err(NotImplemented)`.
- `Entry.embedding` is reserved and omitted from Markdown/TSV/JSON.
- CLI `--semantic` warns and falls back to BM25/FTS5.

## 11. CLI cookbook

```bash
realwor knowledge --categories
realwor knowledge empirical-science
realwor knowledge "ฟิสิกส์ควอนตัม"
realwor knowledge --domain symbolic-systems
realwor knowledge --domain ai-operations
realwor knowledge --entry-type domain-overview
realwor knowledge --epistemic formal
realwor knowledge --limit 5 --min-score 0.3 "time"
realwor knowledge --id empirical-science-research
realwor knowledge build
realwor knowledge open empirical-science-research
realwor knowledge history empirical-science-research
realwor knowledge lint
realwor knowledge reconcile
realwor knowledge export --format json --out kb.json
realwor knowledge export --format tsv --out kb.tsv
realwor knowledge import --format json --in kb.json [--mode merge|replace] [--force]
realwor knowledge --data-dir <vault-root> ...
```

Environment: `REALWOR_KNOWLEDGE_DIR` selects the vault/legacy data root;
default is the compiled `crates/knowledge` root. Legacy TSV-only directories
remain supported.

## 12. Tests / limitations

- Tests: `crates/knowledge/tests/{knowledge,upgrade,vault}.rs`,
  `crates/cli/tests/{cli,knowledge_cli,vault_cli}.rs`, unit tests and doctest.
  Test suite: 248 passed, 0 failed, 0 ignored.
- `rusqlite` with bundled SQLite is the one external dependency, required for
  real FTS5.
- Limitations: the 9 documents are syntheses, not peer-reviewed papers; there
  is no coverage guarantee that every possible topic is included; no
  embeddings/semantic search; no network fetch.
- Full docs: [`README.md`](README.md), [`DECISIONS.md`](DECISIONS.md),
  [`TODO_EPISTEMIC.md`](TODO_EPISTEMIC.md),
  [`TODO_PROVENANCE.md`](TODO_PROVENANCE.md),
  [`PROMPTING_GUIDE.md`](PROMPTING_GUIDE.md).
