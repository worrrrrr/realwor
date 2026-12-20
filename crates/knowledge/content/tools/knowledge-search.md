---
title: "Knowledge Search Tool"
description: "ข้อกำหนดของเครื่องมือค้นหา Second Brain รองรับคำค้น ตัวกรอง category/tag/status และการจัดอันดับผลลัพธ์"
tags: [tool, search, knowledge-base, retrieval, specification]
status: active
version: 1.0.0
author: "Realwor Knowledge Base"
model: any
tools: []
skills: []
created: 2026-12-19
updated: 2026-12-19
---

# Knowledge Search Tool

## วัตถุประสงค์
ค้นหา note ใน knowledge base แบบ full-text พร้อมตัวกรองและจัดอันดับตามความเกี่ยวข้อง เพื่อดึง prompt, agent, skill หรือ tool ที่ตรงงานมาใช้โดยไม่ต้องโหลดทั้งคลังเข้า context

## สัญญาของเครื่องมือ (Tool Contract)
### Input
```json
{
  "query": "string (required) — คำค้น รองรับ filter syntax",
  "limit": "integer (optional, default 20)",
  "offset": "integer (optional, default 0)"
}
```

### รูปแบบ query
| รูปแบบ | ความหมาย | ตัวอย่าง |
| --- | --- | --- |
| คำทั่วไป | ต้องปรากฏทุกคำ (AND) | `markdown curation` |
| `"ข้อความ"` | ต้องมีวลีตรงกัน | `"high detail"` |
| `category:<name>` | กรองหมวด | `category:prompt` |
| `tag:<tag>` | กรองแท็ก | `tag:research` |
| `status:<status>` | กรองสถานะ | `status:active` |
| `-คำ` | ตัด note ที่มีคำนี้ | `-draft` |

### Output
```json
{
  "query": "string",
  "total": 3,
  "hits": [
    {
      "id": "prompts/deep-research-analyst",
      "title": "Deep Research Analyst",
      "category": "prompt",
      "description": "...",
      "tags": ["research", "analysis"],
      "status": "active",
      "score": 42.5,
      "snippet": "…ข้อความรอบจุดที่พบ…",
      "matched_terms": ["research"],
      "path": "brain/prompts/deep-research-analyst.md"
    }
  ]
}
```

## พฤติกรรมและอันดับ
- ค้นใน title, description, tags, slug, headings และ body
- น้ำหนัก: title > tags > description > slug > headings > body
- ผลลัพธ์เรียงตาม score จากมากไปน้อย แล้วตาม title และ id เพื่อให้ผลคงที่
- ถ้าไม่ระบุคำค้นแต่ระบุตัวกรอง จะได้รายการ note ตามตัวกรอง
- `total` คือจำนวนทั้งหมดก่อนแบ่งหน้า

## ตัวอย่างการเรียก
```text
knowledge_search(query="category:prompt tag:research evidence", limit=5)
knowledge_search(query="tag:thai documentation")
knowledge_search(query="category:tool calculator")
knowledge_search(query="category:agent -deprecated")
```

## ข้อผิดพลาด
| error | สาเหตุ | วิธีแก้ |
| --- | --- | --- |
| invalid category | filter category ไม่รู้จัก | ใช้ prompt/agent/skill/tool |
| invalid note file | frontmatter parse ไม่ได้ | เปิดไฟล์ที่ระบุใน error แล้วแก้ frontmatter |
| io error | อ่านโฟลเดอร์ไม่ได้ | ตรวจสิทธิ์และ path ของ knowledge base |

## ข้อจำกัดและความปลอดภัย
- เป็นการค้นหาแบบ local ไม่ส่งข้อมูลออกนอกเครื่อง
- ไม่แก้ไขไฟล์ (read-only)
- ไม่คืนเนื้อหาเต็มเพื่อประหยัด context ให้โหลด note เต็มด้วย id เมื่อเลือกแล้ว
- หาก note มีเนื้อหาลับ ไม่ควรเก็บไว้ใน knowledge base ตั้งแต่ต้น

## เกณฑ์คุณภาพ
- ผลลัพธ์ต้อง deterministic สำหรับข้อมูลเดียวกัน
- snippet ต้องไม่ตัดกลาง UTF-8 character
- ต้องรองรับข้อความไทยและอังกฤษ

## ความเชื่อมโยง
- ใช้งานใน [[agents/knowledge-orchestrator]] และ [[agents/research-agent]]
- เนื้อหาที่ค้นได้จัดเก็บตาม [[skills/second-brain-curation]]
