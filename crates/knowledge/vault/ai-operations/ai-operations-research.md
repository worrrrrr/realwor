---
id: "ai-operations-research"
category: "ai-operations"
domain: "ai-operations"
entry_type: "domain-overview"
title_th: "งานวิจัยรวม: ปฏิบัติการ AI"
title_en: "Research Synthesis: AI Operations"
aliases:
  - "ai-operations"
  - "AI Operations"
  - "ปฏิบัติการ AI"
tags:
  - "research"
  - "domain-overview"
  - "ai-operations"
  - "synthesis"
epistemic: empirical
confidence: medium
source: "curated:realwor-session"
last_reviewed: "2026-12-16"
related_ids:
  - "empirical-science-research"
  - "formal-science-research"
contradicts: []
version: 1
---

## Summary (TH)

เอกสารนี้เป็นคู่มือปฏิบัติสำหรับใช้ AI (ปัญญาประดิษฐ์) ทำงานจริง: เริ่มจาก outcome, เขียนพรอมป์ที่มีเกณฑ์ตรวจสอบ, ใช้ bounded authority, ตรวจผลด้วยคำสั่ง/หลักฐาน, วัดผลด้วยตัวเลขจริง และทำซ้ำได้ เอกสารมีตัวอย่างพรอมป์ที่คัดลอกไปใช้ได้ ผลลัพธ์ตัวอย่างจากโปรเจกต์นี้ และแบบฝึกหัดพร้อมเกณฑ์ผ่าน

## Summary (EN)

This is a practical handbook for getting real work from AI: start from an outcome, write prompts with explicit success checks, bound authority, verify with commands and artifacts, measure results with real numbers and make runs reproducible. It includes copy-paste prompt templates, worked results from this project and exercises with pass criteria.

## Body (TH)

### บทคัดย่อ

เอกสารนี้ไม่ใช่คู่มือทฤษฎีปัญญาประดิษฐ์ แต่เป็นคู่มือปฏิบัติสำหรับใช้ AI ให้ส่งมอบงานที่ตรวจสอบได้ "AI Operations" ในที่นี้หมายถึงวิธีเปลี่ยนคำสั่งให้เป็นชิ้นงานจริง เช่น โค้ดที่ทดสอบผ่าน เอกสารวิจัยที่ build ผ่าน หรือการวัดผลการค้นหาที่มีตัวเลขรองรับ

### 1. หลังอ่านจบ คุณจะทำอะไรได้

1. เขียนงานเป็น Outcome + Acceptance checks แทนคำว่า "ช่วยทำให้ดีขึ้น"
2. คัดลอกพรอมป์ไปใช้กับงานแก้บั๊ก เพิ่มเอกสารresearch ตรวจข้อมูล และลบไฟล์อย่างปลอดภัย
3. อ่านผลลัพธ์ของ AI และแยก "คำอธิบาย" ออกจาก "หลักฐานที่รันได้"
4. รู้ว่าเมื่อใดต้องหยุดและถามกลับ เพราะข้อกำหนดขัดกันหรือข้อมูลไม่พอ
5. วัดผลด้วยตัวเลข เช่น จำนวน test, จำนวน result, precision/recall และบันทึกคำสั่งที่ใช้

### 2. AI Operations คืออะไร: วงจร 6 ขั้น

| ขั้น | ทำอะไร | หลักฐานที่ต้องเห็น |
| --- | --- | --- |
| 1. Outcome | บอกผลลัพธ์ที่ต้องการเป็นประโยคเดียว | ข้อความ goal ที่วัดได้ |
| 2. Context | ให้ไฟล์ ข้อตกลง และเหตุผลของ invariant | path/ไฟล์ที่เกี่ยวข้อง |
| 3. Bounded authority | บอกว่าอะไรแก้ได้ อะไรห้ามแตะ | scope ใน prompt |
| 4. Act | ให้ agent ลงมือและแก้ปัญหาเอง | diff / ไฟล์ที่เปลี่ยน |
| 5. Verify | รัน test/build/lint/eval และรายงานค่าจริง | stdout/stderr/ตัวเลข |
| 6. Report | สรุปผล ความเสี่ยง และสิ่งที่ยังไม่ได้ตรวจ | รายงานที่ตรวจซ้ำได้ |

ถ้าขั้นใดไม่มีหลักฐาน ให้ถือว่ายังไม่เสร็จ อย่าเชื่อคำว่า "น่าจะผ่าน"

### 3. Quickstart: พรอมป์ที่ใช้ได้ทันที

```text
Goal: <ผลลัพธ์ที่ต้องการในประโยคเดียว>
Why: <เหตุผล/ข้อตกลงที่ต้องรักษา>
Scope: <โฟลเดอร์หรือไฟล์ที่แก้ได้; ห้ามแตะส่วนอื่น>
Acceptance checks:
  1. <คำสั่งหรือเงื่อนไขที่ตรวจได้>
  2. <test/ lint/ build ที่ต้องผ่าน>
  3. <ผลลัพธ์ปลายทาง>

Non-goals: <สิ่งที่ไม่ต้องทำ>
Report: <ให้สรุปคำสั่งที่รัน, จำนวน test, diff และความเสี่ยง>
```

ตัวอย่างที่กรอกแล้วสำหรับงานเพิ่มเนื้อหา knowledge:

```text
Goal: อัปเดตเอกสาร ai-operations-research.md ให้มีตัวอย่างที่ใช้งานได้จริง
Why: vault เป็น source of truth; data/entries.tsv เป็น generated export
Scope: แก้ crates/knowledge/vault/ai-operations/ai-operations-research.md เท่านั้น
Acceptance checks:
  1. realwor knowledge build ผ่านและสร้าง 9 entries
  2. realwor knowledge lint -> status: clean
  3. realwor knowledge --domain ai-operations คืนเอกสารนี้
Non-goals: ไม่ลบ vault ไม่แตะไฟล์ test
Report: แปะคำสั่งที่รัน, จำนวน entry, ผล lint และ diff
```

### 4. Lab 1: แก้บั๊กให้ผ่าน test (outcome-first + verification gates)

สถานการณ์: test หนึ่งตัวล้มเหลวและคุณไม่รู้สาเหตุ

พรอมป์ที่ใช้:

```text
Goal: ทำให้ cargo test -p realwor-knowledge ผ่าน โดยไม่ลบหรืออ่อนข้อกำหนด test เดิม
Why: test เดิมเป็น regression guard และต้องรักษาพฤติกรรมไว้
Scope: crates/knowledge/src และ test ที่เพิ่มใหม่; ห้ามแก้ test เดิมให้ผ่าน
Acceptance:
  1. ก่อนแก้ แสดง failure message จริง
  2. หลังแก้ รัน test เต็มและรายงาน passed/failed
  3. git diff --stat แสดงขอบเขตการแก้
  4. อธิบายสาเหตุและวิธีแก้สั้น ๆ
Report: failure ก่อนแก้, ผลหลังแก้, ไฟล์ที่แก้
```

ผลที่ควรได้คือรายงานที่มีตัวเลข เช่น

```text
test result: ok. 248 passed; 0 failed; 0 ignored
```

สิ่งที่ต้องตรวจเอง: diff ต้องไม่ลบ test และต้องไม่แก้ expected value เพื่อให้ผ่านโดยไม่มีเหตุผล

### 5. Lab 2: ทำงานวิจัย/เอกสารให้ build ผ่าน (context + reproducibility)

สถานการณ์: ต้องเพิ่มตัวอย่างปฏิบัติลงในเอกสาร ai-operations-research

พรอมป์:

```text
Goal: เพิ่มส่วน "ตัวอย่างที่ใช้งานได้จริง" ใน ai-operations-research.md
Why: ผู้อ่านต้องทำตามได้จริง ไม่ใช่มีแต่คำอธิบายเชิงนามธรรม
Scope: crates/knowledge/vault/ai-operations/ai-operations-research.md
Context: เอกสารใช้ 4 top-level sections ต่อ domain, heading ย่อยต้องใช้ ###/#### เท่านั้น
Acceptance:
  1. realwor knowledge build
  2. realwor knowledge lint -> status: clean
  3. grep หัวข้อ "Lab 1" ใน body ไทยและอังกฤษ
Report: คำสั่งที่รันและ stdout จริง
```

ผลลัพธ์จากโปรเจกต์นี้ (รันจริง):

```text
Built data/index.sqlite (FTS5) for 9 entries
Wrote data/entries.tsv (generated export)
Knowledge lint — 9 entries
duplicate candidates: 0
invalid domains: 0
invalid entry types: 0
status: clean
```

เหตุผลที่ต้องมี build/lint: ถ้าเพิ่มเนื้อหาที่มีบรรทัดใหม่ลงใน TSV โดยไม่ escape ไฟล์จะแตกเป็นหลายพันบรรทัด และ error แบบนี้เคยเกิดจริง:

```text
error: line 1: expected 11 tab-separated fields, found 9
```

วิธีแก้คือ escape newline/tab/backslash ตอน export และ unescape ตอน parse (ดู `escape_tsv_field`/`unescape_tsv_field`) แล้ว rebuild

### 6. Lab 3: วัดผลการค้นหา ไม่ใช่เดา (evaluation + Thai/BM25)

สถานการณ์: ต้องการให้ค้นหา "ฟิสิกส์ควอนตัม" ได้ผลตรงและไม่คืนทั้งคลัง

พรอมป์:

```text
Goal: วัดคุณภาพการค้นหาภาษาไทยด้วยชุดคำถาม 5 คำถาม
Why: ต้องมีตัวเลขก่อน/หลัง ไม่ใช่ตัดสินจากความรู้สึก
Acceptance:
  1. รัน knowledge --limit 5 "ฟิสิกส์ควอนตัม"
  2. รายงานจำนวน match, top-1 id, และผลของ no-match query
  3. เปรียบเทียบกับ baseline ที่เคยคืน 71/78
  4. ปรับ coverage threshold แล้วรัน test อีกครั้ง
Report: ตาราง before/after + คำสั่งที่ใช้
```

ตัวอย่างผลลัพธ์ปัจจุบัน:

```text
Knowledge — 8 match(es) for 'ฟิสิกส์ควอนตัม'
1. meta-epistemology-research ...
```

ถ้าต้องการ narrower ให้ใช้ `--domain empirical-science` หรือ `--category empirical-science` และดูว่าผลยังตรงหรือไม่

### 7. Lab 4: ลบ/แทนที่ไฟล์อย่างมีขอบเขต (bounded authority)

สถานการณ์: ต้องลบ vault เดิมและสร้างใหม่เป็น 9 เอกสารต่อ domain

พรอมป์ต้องระบุ permission และ path ให้ชัด:

```text
Goal: แทนที่ crates/knowledge/vault ด้วยโฟลเดอร์ที่มี 9 เอกสารวิจัยต่อ domain
Why: ผู้ใช้สั่งให้ลบของเดิมและทำใหม่เป็น research ต่อ domain
Scope: ลบ/เขียนได้เฉพาะ crates/knowledge/vault; ห้ามแตะ src, tests, data
Steps: สำรอง vault เดิมไปที่ target/, สร้าง 9 เอกสาร, ตรวจโครงสร้าง
Acceptance:
  1. จำนวนไฟล์ใน vault = 9
  2. realwor knowledge build -> 9 entries
  3. realwor knowledge lint -> status: clean
  4. cargo test --workspace -> 248 passed
Report: จำนวนไฟล์, ตัวอย่าง path, ผล build/lint/test
```

ผลที่รันจริงในโปรเจกต์นี้:

```text
replaced vault; files: 9
Built data/index.sqlite (FTS5) for 9 entries
Knowledge lint — 9 entries
status: clean
passed=248 failed=0 ignored=0
```

ถ้าไม่ระบุขอบเขตหรือไม่อนุญาตให้ลบ ให้ agent หยุดและถามก่อน

### 8. พรอมป์อ่อน vs พรอมป์แข็ง

| งาน | พรอมป์อ่อน | ปัญหาที่เกิด | พรอมป์แข็งที่ใช้แทน |
| --- | --- | --- | --- |
| แก้บั๊ก | "ช่วยแก้โค้ดให้ทำงาน" | ไม่รู้จะตรวจอะไร แก้เกินขอบเขต | ระบุ test, ไฟล์, outcome, ห้ามลบ test |
| เขียนเอกสาร | "เขียนเรื่อง AI ให้ละเอียด" | ได้ข้อความยาวแต่ใช้ไม่ได้ | ระบุผู้อ่าน, ตัวอย่าง, เกณฑ์ผ่าน, ไฟล์ปลายทาง |
| ลบไฟล์ | "จัดการ vault ให้เรียบร้อย" | ลบผิดไฟล์หรือไม่รู้ว่าลบอะไร | ระบุ path, จำนวนไฟล์ปลายทาง, backup, ขออนุญาต |
| วัดผล | "ทำให้ค้นหาดีขึ้น" | ไม่มี baseline/ตัวเลข | ระบุ query, metric, before/after, เกณฑ์ผ่าน |

### 9. แม่แบบพรอมป์พร้อมใช้

#### 9.1 แก้บั๊ก

```text
Goal: <test นี้ผ่าน>
Scope: <ไฟล์ที่แก้ได้>; ห้ามแก้ test เดิม
Acceptance: failure ก่อนแก้, test เต็มผ่าน, diff แสดงขอบเขต
Report: สาเหตุ, วิธีแก้, ผลรัน
```

#### 9.2 เพิ่มเนื้อหาในเอกสารวิจัย

```text
Goal: เพิ่มหัวข้อ <หัวข้อ> ใน <domain>-research.md
Why: <เหตุผล/ผู้อ่าน>
Scope: ไฟล์ research เดียว
Acceptance: build, lint clean, search --domain คืนเอกสารนี้
Report: คำสั่งและ stdout
```

#### 9.3 สรุป/ตรวจข้อความโดยไม่แต่งแหล่งที่มา

```text
Goal: สรุปข้อความจาก <source> เป็น 5 ข้อ
Constraints: อ้างเฉพาะสิ่งที่ปรากฏใน source; ถ้าข้อมูลไม่พอให้เขียน "ไม่ทราบ"
Acceptance: ทุกข้อมีที่มา; แยกข้อเท็จจริงจากความเห็น
```

#### 9.4 สกัดข้อมูลเป็น JSON (few-shot + XML)

```text
<task>สกัดชื่อ อีเมล และวันที่จากข้อความ</task>
<schema>{"name":"string","email":"string","date":"YYYY-MM-DD"}</schema>
<example>
  <input>สมชาย โทร 02-123-4567 อีเมล somchai@example.com วันที่ 2026-12-16</input>
  <output>{"name":"สมชาย","email":"somchai@example.com","date":"2026-12-16"}</output>
</example>
<input>...</input>
```

ตรวจผลด้วย JSON parser และตรวจว่าคีย์ครบ อย่าเชื่อเพียงว่า "หน้าตาเหมือน JSON"

#### 9.5 ตรวจงานของ agent (review/QA)

```text
Goal: ตรวจว่างานนี้ตรง acceptance หรือไม่
Scope: อ่าน diff, test output, lint output
Acceptance: ระบุผ่าน/ไม่ผ่านเป็นข้อ; อ้าง file:line หรือ command output
Rules: ห้ามแก้โค้ด; ห้ามสรุปว่าผ่านถ้าไม่มีหลักฐาน
```

#### 9.6 ลบ/ย้ายข้อมูล

```text
Goal: ลบ/ย้าย <path> ตามที่ระบุเท่านั้น
Scope: ระบุ absolute path และจำนวนไฟล์ที่คาด
Safety: สำรองก่อน; dry-run; แสดงรายการจะลบก่อนลบจริง
Acceptance: path ตรง, จำนวนไฟล์ตรง, ไม่มีไฟล์นอก scope เปลี่ยน
```

### 10. 13 หัวข้อในเอกสารนี้ใช้เมื่อไหร่

| หัวข้อ | ใช้เมื่อ | หลักฐานผลลัพธ์ |
| --- | --- | --- |
| Outcome-first prompting | เริ่มงานใหม่ | acceptance checks |
| Context and why | งานมี invariant/ไฟล์จำนวนมาก | path + invariant |
| Verification gates | ก่อนบอกว่าเสร็จ | test/build/lint output |
| Bounded authority | งานลบ/แก้ไฟล์/ใช้เครื่องมือ | scope + diff |
| Evaluation awareness | ทำแบบทดสอบ/benchmark | held-out set + ตัวเลข |
| Effort and settings | เลือกโมเดล/งบ | บันทึก version/settings |
| Few-shot and XML | ต้องได้ format แน่นอน | valid JSON/schema |
| Conflict and redundancy | พรอมป์ยาว/ขัดกัน | รายการข้อขัดแย้งที่แก้ |
| Reproducibility and locks | ต้องรันซ้ำได้ | lockfile + คำสั่ง |
| Sandbagging and reward hacking | ตัวชี้วัดอาจโกงได้ | ตรวจ test/eval code |
| Neuralese and auditability | ต้องอธิบาย/ตรวจสอบ | log + artifact |
| Thai search and BM25 | ค้นหาภาษาไทย | precision/recall/ตัวอย่าง query |

### 11. แบบฝึกหัดพร้อมเกณฑ์ผ่าน

1. เขียนพรอมป์สำหรับ "แก้ test ที่ล้ม" ให้มี outcome, scope, acceptance, report — ผ่านเมื่อเพื่อนอีกคนรันตามแล้วได้หลักฐานเดียวกัน
2. เพิ่มหัวข้อใหม่ 1 หัวข้อใน `formal-science-research.md` แล้วรัน build/lint — ผ่านเมื่อ `status: clean` และ search --domain คืนเอกสารนี้
3. แก้พรอมป์อ่อน "ทำให้ AI เขียนดีขึ้น" ให้เป็นพรอมป์ที่วัดผลได้ — ผ่านเมื่อมีอย่างน้อย 3 acceptance checks และระบุสิ่งที่ห้ามทำ

### 12. ข้อจำกัด

AI อาจให้คำตอบที่ฟังดูดีแต่ผิด และคำอธิบายของมันไม่ใช่หลักฐาน ต้องตรวจด้วย test/log/diff/ตัวเลขจริง งานลบไฟล์หรือแก้ข้อมูลต้องมีขอบเขตและ backup ชัดเจน ผลลัพธ์อาจเปลี่ยนตามเวอร์ชันโมเดลและค่าตั้ง ควรบันทึกและรันซ้ำ

### แหล่งอ้างอิงและที่มา

- บันทึกเซสชันจริงของโปรเจกต์นี้ (curated:realwor-session): คำสั่ง build/lint/test และผลลัพธ์ที่แสดงในเอกสารนี้
- เอกสารใน vault: `formal-science-research` (ระเบียบวิธี), `computing-research` (FTS/SQL), `symbolic-systems-research` (ข้อจำกัดของระบบสัญลักษณ์)

## Body (EN)

### Abstract

This is not a theory textbook. It is a practical handbook for using AI to deliver verifiable work. AI Operations here means turning instructions into artifacts: code that passes tests, research documents that build and lint, or search changes backed by measured numbers.

### 1. What you can do after reading

1. Write work as Outcome + Acceptance checks instead of "make it better".
2. Copy prompts for fixing bugs, adding research content, checking data and safely deleting files.
3. Read AI output and separate explanations from runnable evidence.
4. Stop and ask when requirements conflict or data is missing.
5. Measure results with numbers such as test counts, result counts, precision/recall, and record commands.

### 2. AI Operations in six steps

| Step | What to do | Evidence you must see |
| --- | --- | --- |
| 1. Outcome | State the desired result in one sentence | a measurable goal |
| 2. Context | Give files, conventions and invariant reasons | relevant paths |
| 3. Bounded authority | Say what may be edited and what is off-limits | scope in the prompt |
| 4. Act | Let the agent do the work and solve problems | diff / changed files |
| 5. Verify | Run tests/build/lint/eval and report real values | stdout/stderr/numbers |
| 6. Report | Summarize results, risks and unchecked areas | reproducible report |

If a step lacks evidence, it is not done. Do not trust "it should pass".

### 3. Quickstart prompt

```text
Goal: <desired result in one sentence>
Why: <reason / invariant to preserve>
Scope: <editable folders or files; do not touch ...>
Acceptance checks:
  1. <runnable condition>
  2. <test/lint/build that must pass>
  3. <end-to-end outcome>
Non-goals: <what not to do>
Report: <commands run, test counts, diff and risks>
```

Filled example for a knowledge update:

```text
Goal: Update ai-operations-research.md with practical examples
Why: the vault is the source of truth; data/entries.tsv is generated
Scope: only crates/knowledge/vault/ai-operations/ai-operations-research.md
Acceptance checks:
  1. realwor knowledge build succeeds with 9 entries
  2. realwor knowledge lint returns status: clean
  3. realwor knowledge --domain ai-operations returns this document
Non-goals: do not delete the vault or edit tests
Report: commands run, entry count, lint output and diff
```

### 4. Lab 1: fix a failing test (outcome-first + verification gates)

Prompt:

```text
Goal: make cargo test -p realwor-knowledge pass without deleting or weakening existing tests
Why: existing tests are regression guards
Scope: crates/knowledge/src and new tests only; do not change old tests to pass
Acceptance:
  1. show the real failure before the fix
  2. run the full test suite after the fix and report passed/failed
  3. show git diff --stat for the scope
  4. explain cause and fix briefly
Report: pre-fix failure, post-fix result, changed files
```

Expected evidence:

```text
test result: ok. 248 passed; 0 failed; 0 ignored
```

Check the diff yourself: no deleted tests and no expected-value change without a reason.

### 5. Lab 2: make a research document build (context + reproducibility)

Prompt:

```text
Goal: add a "working examples" section to ai-operations-research.md
Why: readers need actions, not abstract description
Scope: crates/knowledge/vault/ai-operations/ai-operations-research.md
Context: one research doc per domain; subheadings must use ###/####
Acceptance:
  1. realwor knowledge build
  2. realwor knowledge lint -> status: clean
  3. grep finds "Lab 1" in Thai and English bodies
Report: commands and real stdout
```

Real result from this project:

```text
Built data/index.sqlite (FTS5) for 9 entries
Wrote data/entries.tsv (generated export)
Knowledge lint — 9 entries
duplicate candidates: 0
invalid domains: 0
invalid entry types: 0
status: clean
```

Why build and lint matter: unescaped newlines in TSV fields break the file into thousands of lines; this error occurred in the project:

```text
error: line 1: expected 11 tab-separated fields, found 9
```

The fix was escaping newline/tab/backslash on export and unescaping on parse (`escape_tsv_field`/`unescape_tsv_field`), then rebuilding.

### 6. Lab 3: measure search results instead of guessing (evaluation + Thai/BM25)

Prompt:

```text
Goal: measure Thai search quality with five test queries
Why: decisions need numbers, not intuition
Acceptance:
  1. run knowledge --limit 5 "ฟิสิกส์ควอนตัม"
  2. report match count, top-1 id and a no-match query result
  3. compare with the historical baseline that returned 71/78
  4. adjust the coverage threshold and rerun tests
Report: before/after table and commands
```

Current result:

```text
Knowledge — 8 match(es) for 'ฟิสิกส์ควอนตัม'
1. meta-epistemology-research ...
```

Use `--domain empirical-science` or `--category empirical-science` to narrow and check that results stay relevant.

### 7. Lab 4: replace files with bounded authority

Prompt must state permission and path:

```text
Goal: replace crates/knowledge/vault with nine per-domain research documents
Why: the user requested deleting the old vault and rebuilding it as research per domain
Scope: delete/write only under crates/knowledge/vault; do not touch src, tests or data
Steps: back up the old vault to target/, create nine documents, check structure
Acceptance:
  1. file count in vault = 9
  2. realwor knowledge build -> 9 entries
  3. realwor knowledge lint -> status: clean
  4. cargo test --workspace -> 248 passed
Report: file count, sample paths, build/lint/test output
```

Real output from this project:

```text
replaced vault; files: 9
Built data/index.sqlite (FTS5) for 9 entries
Knowledge lint — 9 entries
status: clean
passed=248 failed=0 ignored=0
```

If deletion is not explicitly allowed or the scope is unclear, the agent must stop and ask.

### 8. Weak versus strong prompts

| Task | Weak prompt | Problem | Strong prompt |
| --- | --- | --- | --- |
| Fix a bug | "fix the code" | no check or scope | test, files, outcome, no test deletion |
| Write research | "write about AI in detail" | long but unusable | reader, examples, file, pass checks |
| Delete files | "clean up the vault" | wrong deletion risk | exact path, target count, backup, permission |
| Measure search | "make search better" | no baseline | query set, metric, before/after, threshold |

### 9. Copy-paste templates

#### 9.1 Bug fix

```text
Goal: <this test passes>
Scope: <editable files>; do not edit existing tests
Acceptance: pre-fix failure, full tests pass, diff shows scope
Report: cause, fix, test output
```

#### 9.2 Add research content

```text
Goal: add <topic> to <domain>-research.md
Why: <reader/reason>
Scope: that research file only
Acceptance: build, lint clean, search --domain returns this document
Report: commands and stdout
```

#### 9.3 Summarize without inventing sources

```text
Goal: summarize <source> into five points
Constraints: cite only what appears in the source; write "unknown" if missing
Acceptance: every point has a source; separate fact from opinion
```

#### 9.4 Extract JSON (few-shot + XML)

```text
<task>Extract name, email and date from the text</task>
<schema>{"name":"string","email":"string","date":"YYYY-MM-DD"}</schema>
<example>
  <input>Somchai, phone 02-123-4567, somchai@example.com, 2026-12-16</input>
  <output>{"name":"Somchai","email":"somchai@example.com","date":"2026-12-16"}</output>
</example>
<input>...</input>
```

Verify with a JSON parser and check required keys; do not trust that it merely looks like JSON.

#### 9.5 Review agent work

```text
Goal: check whether the work meets acceptance
Scope: read diff, test output, lint output
Acceptance: pass/fail per item; cite file:line or command output
Rules: do not edit code; do not claim pass without evidence
```

#### 9.6 Delete/move data

```text
Goal: delete/move <path> only as specified
Scope: exact absolute path and expected file count
Safety: back up first, dry-run, show files before deleting
Acceptance: exact path, exact count, nothing outside scope changed
```

### 10. When to use the topics in this document

| Topic | Use it when | Evidence |
| --- | --- | --- |
| Outcome-first prompting | starting a task | acceptance checks |
| Context and why | many files/invariants | paths + invariants |
| Verification gates | before saying done | test/build/lint output |
| Bounded authority | deleting/editing files/tools | scope + diff |
| Evaluation awareness | benchmark/test tasks | held-out set + numbers |
| Effort and settings | choosing model/budget | version/settings record |
| Few-shot and XML | fixed output format needed | valid JSON/schema |
| Conflict and redundancy | long or contradictory prompt | conflict list fixed |
| Reproducibility and locks | reruns required | lockfile + commands |
| Sandbagging and reward hacking | metrics can be gamed | inspect test/eval code |
| Neuralese and auditability | explanation/audit required | logs + artifacts |
| Thai search and BM25 | Thai search quality | precision/recall + queries |

### 11. Exercises with pass criteria

1. Write a prompt for "fix the failing test" with outcome, scope, acceptance and report. Pass when another person can reproduce the same evidence.
2. Add one new topic to `formal-science-research.md` and run build/lint. Pass when `status: clean` and search --domain returns the document.
3. Rewrite the weak prompt "make AI write better" into a measurable prompt. Pass when it has at least three acceptance checks and explicit prohibitions.

### 12. Limits

AI can sound fluent while being wrong; its explanation is not evidence. Check tests, logs, diffs and numbers. Destructive file/data work needs explicit scope and backups. Results change with model version and settings; record them and rerun.

### References and sources

- Real session records of this project (curated:realwor-session): the build/lint/test commands and outputs shown here.
- Vault documents: `formal-science-research` (method), `computing-research` (FTS/SQL), `symbolic-systems-research` (limits of symbolic systems).

