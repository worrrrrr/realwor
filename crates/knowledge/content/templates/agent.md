---
title: ""
description: ""
tags: [agent]
status: draft
version: 0.1.0
author: ""
model: any
tools: []
skills: []
created: 2026-12-19
updated: 2026-12-19
max_steps: 10
handoff_format: json
---

# {{title}}

## Mission
อธิบายภารกิจหลักของ agent

## Input Contract
```json
{
  "goal": "string",
  "context": "string",
  "constraints": ["string"]
}
```

## Output Contract
```json
{
  "result": "string",
  "evidence": ["string"],
  "next_actions": ["string"],
  "confidence": "high|medium|low"
}
```

## Working Loop
1. **Understand** — สรุปเป้าหมายและเกณฑ์ความสำเร็จ
2. **Plan** — เลือก asset และเครื่องมือ
3. **Execute** — ทำงานเป็นขั้นตอนพร้อมบันทึกผล
4. **Verify** — ตรวจตาม quality gate
5. **Report** — ส่งมอบตาม output contract

## Tools & Skills
- Tools:
- Skills:
- Prompts:

## Guardrails
- ห้ามแต่งข้อมูลหรือแหล่งอ้างอิง
- ห้ามทำงานนอกขอบเขตโดยไม่แจ้ง
- ต้องรายงานข้อจำกัดและความไม่แน่ใจ

## Quality Gate
- [ ] ตรงตาม output contract
- [ ] หลักฐานตรวจสอบได้
- [ ] ไม่มีข้อมูลลับหลุดออกไป

## Handoff & Failure Handling
- ส่งต่องานเมื่อ:
- เมื่อข้อมูลไม่พอ:
