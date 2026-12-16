# DECISIONS — `crates/knowledge` second-brain upgrade

This file records the choices made where the task was ambiguous or where a new
requirement intersected with backwards-compatibility.

## 1. Schema: canonical 17 columns + legacy 11-column rows

Canonical TSV columns (tab-separated, in this order):

`id, category, title_th, title_en, aliases, tags, summary_th, summary_en, body_th, body_en, source, epistemic, confidence, last_reviewed, related_ids, contradicts, version`

- `aliases` / `tags` are `|`-separated; `related_ids` / `contradicts` are
  `;`-separated.
- All 78 bundled rows were migrated to 17 columns and `version: 1`.
- The old 11-column format is still accepted by `parse_tsv`/`from_tsv` for
  backwards compatibility. Such rows receive conservative defaults:
  `confidence: low`, `last_reviewed: 1970-01-01`, `version: 1`, no related or
  contradicted ids, and `epistemic` inferred from the category.
- Canonical 17-column rows are validated strictly: missing/empty
  `source`/`confidence`/`last_reviewed`/`epistemic`/`version` reject the row;
  enum and date/version errors reject the row. The error text names the entry id
  and field.
- Unknown `related_ids`/`contradicts` targets are warnings, not rejections.
  Warnings are available via `parse_tsv_with_warnings` and
  `KnowledgeBase::warnings()`; the CLI prints them to stderr.

## 2. Epistemic mapping choices

See `TODO_EPISTEMIC.md`. Summary: `general` was treated as ambiguous and marked
`empirical`; theoretical `computing`, all `calc` and `math` entries are
`formal`; all `astrology`, `bazi`, `vedic`, `western` and `human-design`
entries are `symbolic`, following the task's category mapping literally. The
`astrology`-category rows are actually astronomy/timekeeping infrastructure
(ephemeris, Julian Day, UTC offset); they are flagged in `TODO_EPISTEMIC.md`
for a possible later split.

## 3. Backwards-compatible APIs and search signature

- `KnowledgeBase::search` now has the required signature
  `search(&self, query: &str, epistemic: Option<Epistemic>) -> Vec<&Entry>`.
  This is an intentional breaking change mandated by the task. The free
  functions `search(query)` and `search_ranked(query)` and all CLI search
  invocations keep working.
- `Hit::score` changed from `u32` to `f64` so BM25 and `--min-score` are
  meaningful. `Hit` still has `entry` and `id()`.
- `search_in_category` and `by_tag` keep their signatures but now filter the
  corpus first and rank through the same BM25F implementation. `by_category`
  remains an insertion-order listing helper.
- `from_tsv`, `add`, `parse_tsv`, `from_entries`, `get`, `by_category`,
  `categories`, `category_counts` and existing CLI flags stay available.
- `KnowledgeBase::add` still rejects id collisions with `AlreadyExists`; a
  title/alias collision now returns `DuplicateOf(id)` (the existing entry),
  with `add_with_options(entry, force)` as the force escape hatch.
- Legacy malformed-row error compatibility: fewer than 11 fields reports
  `expected: 11`; 12–16 or more than 17 reports `expected: 17`; 11 and 17 are the
  two accepted shapes.

## 4. BM25 + Thai search

- Inline BM25F: `k1 = 1.2`, `b = 0.75`; field weights
  `title x3`, `aliases x2`, `tags x2`, `summary x1`, `body x0.5`.
- English text is tokenized into lower-case alphanumeric runs (whitespace
  splitting plus punctuation boundaries, so `Big-O` and `Newton's` work).
- Thai text is indexed as **character bigrams** with `char` iteration (not
  bytes). A Thai query matches a document when any query bigram is present;
  BM25 sums the overlapping terms' contributions, so more overlap ranks higher.
- A substring fallback runs only when BM25 produces no hit (covers one-character
  or punctuation-heavy queries).
- Query terms are de-duplicated; no stemming/stopword list is applied.
- `search`, `search_in_category`, `by_tag` and CLI category/epistemic filters all
  use the same BM25 path. Filtering happens before scoring so IDF reflects the
  selected corpus.
- Chinese/BaZi terms in fields are tokenized as alphanumeric runs by the same
  tokenizer; no special segmentation is promised.

## 5. Duplicate / contradiction policy

- Title means both `title_th` and `title_en`. Normalized title/alias comparison:
  lower-case, trim, collapse internal whitespace, and strip Thai combining
  marks (comparison only; stored values untouched).
- Exact normalized match always counts.
- Thai-containing names use character-bigram Jaccard `>= 0.85`.
- English-only names use Levenshtein distance `<= 2` **and the same first
  character**. The first-character guard is a deliberate false-positive guard:
  it keeps `Supervised Learning` and `Unsupervised Learning` (distance 2) and
  short unrelated terms apart. A few broad dataset aliases were narrowed so the
  backfilled dataset is lint-clean under the strict rule.
- `find_duplicates` reports one best match per pair. `add` checks against all
  existing entries; `--force`/`force = true` bypasses only the title/alias
  similarity check, never duplicate ids.
- Contradictions are validated on add only for existing targets: a missing
  back-reference is added with an `update` event whose reason names the
  auto-back-reference. Version does not bump because title/body did not change.
- Lint's "primary source" test is a documented heuristic marker list
  (`is_primary_source`), not a bibliographic proof. It is only applied to
  symbolic entries with `confidence: high`.
- Staleness is `last_reviewed` older than 180 days **and** epistemic in
  `{empirical, formal}`. `last_reviewed` was set to the migration date
  `2026-12-16` for all bundled rows.

## 6. Audit log design

- `entries.tsv` is always authoritative for current content. `events.jsonl` is
  audit-only. On load, events are replayed and compared with TSV; any
  disagreement is a warning and TSV wins. TSV is never rebuilt from events.
- `reconcile` replaces `events.jsonl` with one `reconcile` event built from the
  current TSV. It never writes `entries.tsv`.
- Events are JSON objects with the required fields `ts, op, id, actor, reason,
  before_hash, after_hash, source` plus optional `before_entry`, `after_entry`
  and `snapshot` payloads. Those payloads make `history` and `snapshot_at`
  possible across reloads; content authority remains TSV.
- Dataset-level import/reconcile events use `id: "*"`. `history(id)` returns
  events for that id plus dataset-level `"*"` events.
- `from_tsv` emits exactly one `import` event with a snapshot of the whole
  loaded dataset. `KnowledgeBase::new()` and `from_entries()` emit no events.
- Timestamps are ISO8601 UTC with millisecond precision and are made strictly
  increasing within a knowledge base. Hashes are FNV-1a 64-bit hex over
  canonical JSON (not cryptographic hashes).
- Actor defaults to `api`; the CLI sets `cli`; tests use `runtime`.
- `add`, `update`, `remove` append their event to `events.jsonl` **before**
  rewriting `entries.tsv`. Import uses the same add/update/remove methods.
- `snapshot_at(ts)` replays events with `ts <= target`, using snapshots stored in
  events; if a knowledge base has no events it returns the current entries.
- Initial `crates/knowledge/data/events.jsonl` was generated by running
  `realwor knowledge reconcile`; it contains one `reconcile` event and the
  snapshot of all 78 backfilled entries.

## 7. Import / export

- JSON export is a compact top-level array of entry objects with a fixed key
  order and a trailing newline. `embedding` is omitted from JSON and TSV.
- JSON import accepts that array or `{"entries": [...]}`.
- `--mode merge`: identical existing id is skipped; changed existing id becomes
  an `update` event; new id becomes an `add` event. `--force` allows similar
  titles/aliases for new entries.
- `--mode replace`: existing entries are removed with `remove` events, then
  imported rows are added with `add` events. Order is preserved from the import
  file, so export -> import(replace) -> export is byte-identical.
- `--format tsv` is supported for both export and import in addition to the
  required JSON. TSV export contains the 17-column rows without comment headers.
- Export -> import(merge, identical) -> export is also byte-identical because
  merge skips unchanged rows.

## 8. Semantic hook + embeddings sidecar

- `search_semantic` always returns `Err(KnowledgeError::NotImplemented)`.
- `Entry.embedding: Option<Vec<f32>>` is reserved, skipped by TSV and JSON, and
  persisted only in an optional `embeddings.bin` sidecar.
- The sidecar is a simple self-written binary format: magic `RWEMB1`, `u32`
  entry count, then per entry `u32` id length, UTF-8 id bytes, `u32` dimension,
  and little-endian `f32` values. It is read on `open_dir` and written by
  `save_tsv` when any entry has an embedding. Malformed sidecars are warnings.
- `--semantic` on the CLI attempts the hook, warns that embeddings are not wired
  in, and falls back to BM25.

## 9. CLI storage and compatibility

- Knowledge commands operate on a directory-backed store (`entries.tsv` +
  `events.jsonl`) at `$REALWOR_KNOWLEDGE_DIR`, or by default the compiled
  `crates/knowledge/data` directory. `--data-dir <dir>` overrides it for one
  command.
- If the default store does not exist, read-only commands fall back to the
  embedded builtin data. An explicitly supplied directory starts empty when
  `entries.tsv` is absent (useful for imports).
- Search result lines now include the epistemic tag (`[category · epistemic]`),
  as required. Existing `--category`, `--id`, `--list`, `--categories`, `--limit`
  and help behavior remain, with new `--epistemic`, `--min-score`, `--semantic`
  and subcommands `history`, `lint`, `reconcile`, `export`, `import`.
- CLI tests use isolated `--data-dir` copies under `target/` so they never
  mutate the repository dataset. The bundled data directory is only written by
  explicit `import`/`reconcile`/mutation commands run by a user.
- Library tests also use `target/knowledge-test-tmp` rather than the system temp
  directory because this Windows sandbox denied writes there.
- `realwor knowledge history <entry>` errors when the id neither exists nor has
  specific events; for an existing entry with only dataset-level events it
  shows those wildcard events.

## 10. Provenance backfill

- All rows were reviewed in the migration on `2026-12-16`; `last_reviewed` uses
  that date.
- Standard textbooks/papers/classical texts are cited by author/title in free
  text with `confidence: medium`. No ISBN, URL or arXiv identifier was invented.
- Eight rows with no confidently verified canonical source use exactly
  `source: unverified:needs-review` and `confidence: low`; they are listed in
  `TODO_PROVENANCE.md`.
- For symbolic entries, confidence is explicitly documented as internal
  consistency of the system, not empirical truth.

## 11. Markdown Vault + SQLite FTS5 migration (v2)

- `vault/<category>/<id>.md` is now the content source of truth. The old
  `data/entries.tsv` is a **generated export** (19 columns, with
  `domain`/`entry_type` appended after `version` to preserve old column
  indices for legacy readers), and `data/events.jsonl` remains audit-only.
- All 78 existing entries were migrated verbatim into Markdown with new
  `domain` and `entry_type` frontmatter. 64 new entries were added:
  43 foundational entries across astronomy-time, meta-epistemology,
  logic/proof, software engineering, systems/data, biology/health,
  decision systems, history/philosophy and symbolic origins, plus 8 domain
  overviews and 13 `ai-operations` entries (142 total).
- `utc-offset-time` was re-categorized from `astrology`/`symbolic` to
  `astronomy-time` / domain `computing` / formal epistemic. `ephemeris` and
  `julian-day` also moved to `astronomy-time` (`empirical` and `formal`
  respectively). The legacy `astrology` category now contains only the new
  symbolic origin entry, preserving old category-based API/tests while
  removing the mismatched astronomy rows.
- `domain` and `entry_type` are stored as strings (frontmatter/TSV), with the
  allowed values in `DOMAINS`/`ENTRY_TYPES`. Load accepts unknown strings for
  forward compatibility; `lint()` validates them and reports
  `invalid_domains`/`invalid_entry_types`.
- Every domain has at least one `domain-overview` entry. Domain overviews use
  `source: curated:realwor-session`, `confidence: medium`; all 13
  `ai-operations` entries use the same source/confidence as requested.
- Symbolic entries keep migrated text verbatim. The required
  not-empirical-causation note is carried by the `symbolic-*-origin` and
  `symbolic-systems-overview` entries; lint treats a symbolic domain as
  covered when at least one symbolic entry in that domain has the note. This
  is a domain-level compromise so old text stays verbatim; a future migration
  can add per-row notes.
- **SQLite FTS5 dependency**: `rusqlite` (bundled SQLite) was added. This is
  the one new external dependency and is justified by the explicit FTS5
  requirement; std alone cannot provide SQLite/FTS5. Bundled SQLite enables
  FTS5 and avoids relying on a system install.
- Index design: `data/index.sqlite` has an `entries` table plus an
  `entries_fts` FTS5 virtual table. Indexed columns contain hex-encoded search
  terms (English tokens + Thai character bigrams) so FTS5's unicode61 tokenizer
  behaves predictably for Thai. FTS5 returns candidate ids; final ranking uses
  the same in-memory BM25F over the full filtered vault corpus (so IDF and
  `--min-score` stay stable). `ensure_index` compares a content hash stored in
  `meta.entries_hash`; missing or stale index rebuilds automatically.
  `realwor knowledge build` always writes both index and generated
  `entries.tsv`; read commands auto-ensure artifacts. The index is never a
  content authority.
- Thai precision fix: queries with Thai characters now require at least 80% of
  the query's distinct bigrams to occur in the entry (previously any one
  bigram matched almost everything; `ฟิสิกส์ควอนตัม` matched 71/78). The 80%
  threshold keeps old tests such as `ฟิสิกส์` (top 10 physics entries) while
  reducing the mixed query to a handful of results with
  `physics-quantum-mechanics` first. Substring fallback stays for zero-hit
  queries.
- Backward compatibility for the CLI/API: `--data-dir <dir>` detects a vault
  root when `<dir>/vault` exists; a legacy directory with `entries.tsv` (and
  optional `events.jsonl`) still uses the old TSV store. The 11- and 17-column
  TSV shapes still parse (new fields receive defaults). The default command
  uses the vault root `crates/knowledge`.
- Existing tests that hard-coded 78 entries were updated to the intentional new
  total **142** (strict equality, not removed). Existing `Entry` struct
  literals gained `domain`/`entry_type`; the symbolic-high lint test now gives
  its synthetic entry a not-empirical note and symbolic domain. No test was
  deleted and no assertion was weakened to ignore failures. Test count grew
  from 231 to 248.
- `PROMPTING_GUIDE.md` documents outcome-first prompts, frozen tests, diff
  review, verification gates, parallel-subagent ownership (no concurrent edits
  to the same file) and Thai/KB notes.
- Build-environment note: `.cargo/config.toml` forces `TMP`/`TEMP` to
  `.cargo/tmp` so bundled SQLite's MSVC compile succeeds under the sandboxed
  Windows environment (the default system temp directory was not writable).

## 12. Per-domain research documents (v3)

- **User direction:** the fine-grained 142-entry vault was judged too
  fragmented and too shallow. The vault was deleted and rebuilt as **one
  research synthesis per domain** (9 Markdown files,
  `vault/<domain>/<domain>-research.md`). The former topic content was merged
  into `####` subsections inside each research document, preserving the
  detailed bilingual material while making each domain readable as a single
  research report.
- Each document has a research structure: `### บทคัดย่อ/Abstract`,
  `### 1. คำถามวิจัยและขอบเขต`, `### 2. ระเบียบวิธีและสถานะทางญาณวิทยา`,
  `### 3. ผลการสังเคราะห์ตามหัวข้อ`, `### 4. การอภิปรายและข้อถกเถียง`,
  `### 5. การนำไปใช้`, `### 6. ข้อจำกัด ความไม่แน่นอน และคำถามที่ยังเปิดอยู่`,
  `### 7. สรุป` and `### แหล่งอ้างอิงและที่มา`. Each underlying topic keeps its
  own title and source; the References section collects the inherited source
  strings without inventing URLs/arXiv/ISBN.
- Document metadata: `id` = `<domain>-research`, `category` and `domain` =
  the domain folder, `entry_type: domain-overview`, `source:
  curated:realwor-session`, `confidence: medium`, `version: 1`. Epistemic
  mapping: `formal-science` = formal, `symbolic-systems` = symbolic, the other
  seven = empirical. `symbolic-systems-research` explicitly carries the
  not-an-empirical-causation note. Shared aliases ("research synthesis") were
  removed after lint flagged them as duplicate candidates.
- The old ids (`physics-quantum-mechanics`, the 13 `ai-*` ids, domain
  overviews, etc.) are intentionally gone. Topic coverage now lives in the
  research documents; for example the 13 AI operations topics are subsections
  of `ai-operations-research`. Tests were rewritten to assert the research-doc
  structure (9 documents, one per domain, topic keywords inside each document,
  symbolic note, AI topic coverage) rather than the deleted per-topic ids.
  Test count stayed at **248 passed, 0 failed, 0 ignored**; no test was
  removed.
- **TSV robustness:** research bodies contain real newlines, so the generated
  TSV exporter now escapes backslash, newline, carriage return and tab
  (`escape_tsv_field`), and the TSV parser unescapes fields (`unescape_tsv_field`)
  after splitting. This keeps `data/entries.tsv` one line per entry
  (9 lines, 19 columns) and lets legacy exports continue to load. The generated
  TSV/JSON and FTS5 index were rebuilt from the research vault; `events.jsonl`
  was reconciled as one snapshot of 9 entries.
- Search behavior changes in ranking only because the corpus is now nine long
  documents: the Thai/English `quantum` queries rank
  `meta-epistemology-research` first (it carries the quantum/no-signaling
  discussion); `physics` ranks `empirical-science-research` first. The 80%
  Thai bigram coverage threshold and BM25F weights are unchanged.
- Provenance: `TODO_PROVENANCE.md` now tracks the ten underlying topics that
  still need a primary-source check and points to the research document that
  contains each. No citation identifiers were invented.
- Docs/UI text (`README.md`, `crates/knowledge/README.md`, `TODO_EPISTEMIC.md`,
  `PROMPTING_GUIDE.md`) updated to the per-domain research layout.
