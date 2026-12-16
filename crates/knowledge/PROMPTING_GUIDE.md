# PROMPTING_GUIDE — Realwor AI Operations Cookbook

This cookbook covers the `ai-operations` vault domain. These are curated
session practices, not external citations; the corresponding entries use
`source: curated:realwor-session`, `confidence: medium`.

## 1. Outcome-first prompts

Start with the result, not the procedure:

```text
Outcome: make `realwor knowledge` read vault/*.md and rebuild data/index.sqlite
when stale.
Acceptance checks:
  - `cargo test --workspace` passes; baseline test names are not deleted.
  - `realwor knowledge build` creates data/index.sqlite (FTS5).
  - deleting the index and running a search auto-rebuilds it.
Non-goals: do not implement embeddings or rewrite the CLI parser.
Constraints: no new heavy dependency unless the prompt requires SQLite/FTS5.
```

State acceptance checks, non-goals, constraints and the output contract. Do not
bundle a long step-by-step recipe unless the method itself is the requirement.

## 2. Context and why

Give the agent the smallest context that changes a decision:

- goal and why the task matters;
- files/folders that are read-only vs editable;
- invariants (for example: `entries.tsv` is generated, `vault/` is the source
  of truth);
- known failure modes to avoid;
- ownership boundaries for concurrent agents.

Keep context non-contradictory. A shorter consistent prompt beats a long prompt
with duplicated rules.

## 3. Verification gates

Before claiming completion, run the checks and paste evidence:

```text
Gate                    Check
----------------------  ----------------------------------------------------
Build                   cargo build -p realwor
Tests                   cargo test --workspace
Schema                  required fields non-empty; counts match vault
 Search                  "ฟิสิกส์ควอนตัม" -> meta-epistemology-research (or the relevant domain research doc)
Index                   build, delete index, search -> index recreated
Lint                    realwor knowledge lint -> status: clean
Diff                    git diff --stat; no deleted/weakened tests
```

If a check cannot run, say which one and why. Never write "should pass" as
evidence.

## 4. Freezing tests and diff review

- Before changing behavior, record the current test count and names.
- Do not delete or weaken tests to make a change pass. If a count assertion
  must change because the dataset intentionally grew, update the number and
  record the reason in `DECISIONS.md`.
- Read the final diff (`git diff`, `git diff --stat`) before summarizing.
- Watch for accidental unrelated modifications (database WAL files, generated
  artifacts outside the task).
- Keep generated artifacts out of the source-of-truth path: edit `vault/`, then
  run `realwor knowledge build`.

## 5. Parallel subagent rules

- Partition work by file ownership; **never let two agents edit the same file
  concurrently**.
- The lead agent owns integration, the final diff and the final test run.
- Give each worker a self-contained task, a list of files it owns and files it
  must not touch.
- Workers return findings/results, not silent merges. If a shared file must
  change, the lead makes that edit after collecting results.
- Re-read files after concurrent work before applying a patch.

## 6. Reproducibility and locks

- Pin dependency versions (see `Cargo.lock`); do not hand-edit lockfile entries.
- Record commands, environment overrides and seed/setting changes.
- Snapshot data before migrations (`vault/`, `events.jsonl`, `entries.tsv`).
- Treat locks as coordination: release them, and prefer optimistic version
  checks over long blocking critical sections.

## 7. Evaluation awareness, sandbagging and reward hacking

- Do not optimize for the appearance of passing a benchmark; satisfy the
  outcome and state limitations honestly.
- Define held-out checks that are not identical to the examples in the prompt.
- Watch for specification gaming (deleting a test, changing expected values
  without justification, or making lint always report "clean").
- Keep generated reasoning subordinate to evidence: logs, command output and
  tests are the audit trail.

## 8. Thai search and KB notes

- Thai has no inter-word spaces: index character bigrams, not whitespace words.
- Match candidate bigrams, then require a coverage threshold so a query with
  two topic words does not match nearly every document (historical old-corpus
  behavior returned 71/78; the current vault uses an 80% threshold and one
  research document per domain).
- Rank with BM25F-style weights: title ×3, aliases ×2, tags ×2, summary ×1,
  body ×0.5. `--min-score` filters the final ranking.
- Use substring fallback only when BM25 returns no hits.
- `vault/` is the content source of truth; `data/entries.tsv` is a generated
  export; `data/index.sqlite` is a rebuildable FTS5 index; `data/events.jsonl`
  is an audit log only.
- `realwor knowledge build` rebuilds index + export. Delete `data/index.sqlite`
  to test auto-rebuild.
- When adding knowledge, extend the matching
  `vault/<domain>/<domain>-research.md` with a `####` topic section inside
  the synthesis body (bilingual, with limitations and sources), then rebuild.
  Do not split the vault back into many tiny per-topic entries.

## 9. Prompt template

```text
Goal: <one sentence outcome>
Why: <why this matters / invariants>
Acceptance: <commands and exact expected evidence>
Constraints: <files, APIs, deps, non-goals>
Ownership: <allowed files; no same-file parallel edits>
Verification: <test/build/lint/search commands to paste>
Report: pass/fail counts, git diff --stat, unresolved risks
```
