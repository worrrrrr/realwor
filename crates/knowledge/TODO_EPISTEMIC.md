# TODO — epistemic / taxonomy layer

The vault is organized as **one research synthesis per domain** — nine
documents in `vault/<domain>/<domain>-research.md`:

| Domain | Document id | Epistemic |
| --- | --- | --- |
| `empirical-science` | `empirical-science-research` | `empirical` |
| `formal-science` | `formal-science-research` | `formal` |
| `computing` | `computing-research` | `empirical` |
| `symbolic-systems` | `symbolic-systems-research` | `symbolic` |
| `cognitive-learning` | `cognitive-learning-research` | `empirical` |
| `meta-epistemology` | `meta-epistemology-research` | `empirical` |
| `humanities-history` | `humanities-history-research` | `empirical` |
| `applied-tools` | `applied-tools-research` | `empirical` |
| `ai-operations` | `ai-operations-research` | `empirical` |

Counts: empirical 7, formal 1, symbolic 1. Every document has
`entry_type: domain-overview`; within the document, each former topic is a
`####` subsection so the vault stays deep instead of splitting into many tiny
entries.

## Decisions and follow-ups

- [x] The previous 142 per-topic entries were consolidated into these nine
  research documents; the old categories/folders and ids were removed.
- [x] `utc-offset-time` and the astronomy/timekeeping topics now sit inside
  `computing-research`, `empirical-science-research` or
  `formal-science-research` respectively, not inside a symbolic system.
- [x] `symbolic-systems-research` carries the required not-an-empirical-
  causation note (`not an empirical causation claim`). Confidence on symbolic
  material reflects internal consistency, not empirical truth.
- [x] `ai-operations-research` contains all 13 operational topics (prompting,
  verification, authority, evaluation, settings, few-shot/XML, conflict,
  reproducibility, sandbagging/reward hacking, neuralese and Thai search/BM25).
- [ ] Re-check topic-level attribution every time a research document is
  edited; an entry is only "research-grade" when its claims, limits and
  references are visible in the text.
- [ ] Verify domain/entry_type values with `realwor knowledge lint` after any
  vault edit.

## Schema

Frontmatter is the source of truth:

`id, category, domain, entry_type, title_th, title_en, aliases, tags,
epistemic, confidence, source, last_reviewed, related_ids, contradicts, version`

`data/entries.tsv` is a generated 19-column export; `data/index.sqlite` is the
rebuildable FTS5 index. TSV fields are single-line: newlines/tabs/backslashes
are escaped on export and unescaped on read. Legacy 11- and 17-column TSV rows
still load for backwards compatibility.
