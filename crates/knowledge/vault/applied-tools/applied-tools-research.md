---
id: "applied-tools-research"
category: "applied-tools"
domain: "applied-tools"
entry_type: "domain-overview"
title_th: "งานวิจัยรวม: เครื่องมือประยุกต์"
title_en: "Research Synthesis: Applied Tools"
aliases:
  - "applied-tools"
  - "Applied Tools"
  - "เครื่องมือประยุกต์"
tags:
  - "research"
  - "domain-overview"
  - "applied-tools"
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

เอกสารนี้รวบรวมความรู้เชิงพฤติกรรมของเครื่องมือที่ใช้งานจริงในโปรเจกต์ เช่น เอนจินการคำนวณและกฎการตีความแบบ rule-based โดยแยกสิ่งที่ implement แล้วออกจากแผนและข้อจำกัด เอกสารนี้รวบรวม 7 หัวข้อหลักจากบันทึกย่อยเป็นบทสังเคราะห์เดียว

## Summary (EN)

This document collects behavior knowledge of practical project tools such as the calculation engine and rule-based interpretation, separating implemented behavior from plans and limits. It consolidates 7 core topics from the underlying notes into one synthesis.

## Body (TH)

### บทคัดย่อ

เอกสารนี้รวบรวมความรู้เชิงพฤติกรรมของเครื่องมือที่ใช้งานจริงในโปรเจกต์ เช่น เอนจินการคำนวณและกฎการตีความแบบ rule-based โดยแยกสิ่งที่ implement แล้วออกจากแผนและข้อจำกัด

### 1. คำถามวิจัยและขอบเขต

- ภาพรวมเครื่องมือประยุกต์
- แคลคูลัสเชิงสัญลักษณ์และตัวเลข
- เลขตรง (Exact Arithmetic)
- การแก้สมการพหุนาม
- การแปลงหน่วย
- ภาพรวมโปรเจกต์ Realwor
- การตีความแบบกฎ

- เครื่องมือทำงานอย่างไรกับอินพุตและเอาต์พุตจริง
- ขอบเขตความแม่นยำและข้อผิดพลาดที่คาดหมายคืออะไร
- ควรทดสอบและรายงานผลอย่างไร
- เอกสารใดเป็นข้อเท็จจริงจากโค้ดและเอกสารใดเป็นข้อเสนอ

### 2. ระเบียบวิธีและสถานะทางญาณวิทยา

เอกสารนี้ตรวจจากซอร์สโค้ด คำสั่ง CLI และตัวอย่างเอาต์พุต โดยแยกเวอร์ชันของโค้ดและระบุขอบเขตการคำนวณ เอกสารนี้ไม่ใช่คู่มือการแพทย์ การเงิน หรือกฎหมาย

เอกสารนี้มีสถานะ epistemic: `empirical` และรวม 7 หัวข้อจากบันทึกย่อย โดยแต่ละหัวข้อมีแหล่งที่มาของตัวเองอยู่ในรายการอ้างอิงท้ายเอกสาร

### 3. ผลการสังเคราะห์ตามหัวข้อ

#### 1. ภาพรวมเครื่องมือประยุกต์

ความรู้เรื่องเครื่องมือที่ใช้งานจริง เช่น เครื่องคิดเลขและ utilities ของ Realwor

##### ขอบเขต
Applied tools รวมเอกสารพฤติกรรมของเครื่องมือที่ใช้งานจริง เช่น เอนจิน `calc` ของ Realwor และกฎการตีความแบบ rule-based เนื้อหาจากซอร์สโค้ดอธิบายสิ่งที่โปรแกรมทำจริง ไม่ใช่ทฤษฎีทั่วไป

##### วิธีตรวจสอบ
ข้อความเกี่ยวกับเครื่องมือควรตรวจได้จาก (1) คำสั่งหรือ API (2) อินพุตและเอาต์พุตตัวอย่าง (3) ข้อจำกัด/ข้อผิดพลาดที่คาดหมาย (4) เวอร์ชันของโค้ด เอกสารควรแยก "พฤติกรรมที่ implement แล้ว" ออกจาก "สิ่งที่วางแผนจะทำ"

##### ข้อจำกัด
เครื่องมือมีขอบเขตการคำนวณ ตัวเลข floating point และรูปแบบอินพุตที่จำกัด ผลลำพังจากเอนจินไม่ใช่คำแนะนำทางการแพทย์ การเงิน หรือกฎหมาย และไม่ รับประกัน
#### 2. แคลคูลัสเชิงสัญลักษณ์และตัวเลข

หาอนุพันธ์ตามกฎ power/product/quotient/chain และอินทิกรัลจากกฎพื้นฐานกับ adaptive Simpson quadrature

อินทิกรัลไม่จำกัดเขตมีกฎสำหรับพหุนาม, เชิงเส้น, sin/cos/exp/ln/sqrt และรูป linear-substitution อินทิกรัลจำกัดเขตใช้ antiderivative เมื่อมี หรือ numerical quadrature (tolerance 1e-10, depth 24) ไม่ได้ทำ symbolic integration แบบทั่วไป (by parts, partial fractions, u-substitution)
#### 3. เลขตรง (Exact Arithmetic)

คำนวณเศษส่วนและทศนิยมแบบ rational (i128) โดยไม่ผ่าน binary floating point ถ้าเกินช่วงจึง fallback เป็น f64

ทศนิยมอย่าง 0.1 + 0.2 จึงได้ 0.3 ตรง ๆ เอนจินเก็บเป็นเศษส่วนและแปลงเป็นข้อความแบบ exact หรือ approximate ตามความเหมาะสม
#### 4. การแก้สมการพหุนาม

แก้สมการพหุนามตัวแปรเดียวด้วย Rational Root Theorem, สูตร quadratic และ Durand–Kerner สำหรับดีกรีตั้งแต่ 3 ที่ไม่มีรากตรรกยะ

รองรับรากจริง ซับซ้อน exact/real/complex, multiplicity, identity และ no solution ยังไม่รองรับระบบสมการหรือสมการ trig/log โดยตรง
#### 5. การแปลงหน่วย

แปลงหน่วย length, mass, time, temperature, area, volume, speed, energy, pressure, digital information และ angle

รองรับ alias หลายแบบ เช่น km, kilometers, sq ft, °C, km per hour และ pattern อย่าง convert 10 km to miles, 10 km in miles, how many km in 10 miles อุณหภูมิเป็น affine conversion ส่วน gallon/quart/pint/cup/fl oz ใช้ US customary และไม่มีสกุลเงิน
#### 6. ภาพรวมโปรเจกต์ Realwor

workspace ภาษา Rust ที่รวบรวมเอนจินโหราศาสตร์ เครื่องคิดเลข และฐานความรู้แบบออฟไลน์

สมาชิก workspace: crates/astro (BaZi, Vedic, Western, Human Design), crates/calc (เครื่องคิดเลขแบบ WolframAlpha), crates/knowledge (ฐานความรู้และค้นหา) และ crates/cli (ไบนารี realwor) ทั้งหมดเขียนเองโดยไม่พึ่ง dependency จาก crates.io
#### 7. การตีความแบบกฎ

ข้อความตีความที่สร้างจากตารางคำศัพท์และเงื่อนไขในโค้ด ไม่เรียก AI หรือบริการภายนอก จึงรันออฟไลน์และให้ผลซ้ำได้

ครอบคลุม BaZi, Vedic, Western, Human Design และ synthesis โดย synth แสดงเฉพาะธีมที่อย่างน้อยสองศาสตร์ชี้ตรงกัน ใช้ได้กับดวงหลักและส่วนขยาย transits, synastry, hdcomposite, hdtransit ผ่าน --interpret เป็นกฎเชิงสัญลักษณ์เพื่อการสะท้อนคิด ไม่ใช่คำทำนายทางการแพทย์ การเงิน หรือกฎหมาย

### 4. การอภิปรายและข้อถกเถียง

เครื่องมือคำนวณให้ผลตามแบบจำลองและค่าปัดเศษของมัน ความเข้าใจผิดมักเกิดจากการใช้ผลนอกขอบเขตหรือถือเอาความแม่นยำของตัวเลขเป็นความถูกต้องของข้อสรุป

### 5. การนำไปใช้

ใช้เป็นเอกสารอ้างอิงพฤติกรรมของเครื่องมือ การทดสอบ CLI และการออกแบบเอกสารผู้ใช้

### 6. ข้อจำกัด ความไม่แน่นอน และคำถามที่ยังเปิดอยู่

ขอบเขตจำกัดด้วยความแม่นยำเชิงตัวเลข รูปแบบอินพุต และความหมายของโดเมน เอกสารต้องอัปเดตเมื่อโค้ดเปลี่ยน

### 7. สรุป

เอกสารนี้รวบรวมความรู้เชิงพฤติกรรมของเครื่องมือที่ใช้งานจริงในโปรเจกต์ เช่น เอนจินการคำนวณและกฎการตีความแบบ rule-based โดยแยกสิ่งที่ implement แล้วออกจากแผนและข้อจำกัด เอกสารนี้ควรถูกอ่านเป็นแผนที่ความรู้สำหรับตั้งคำถามและออกแบบการตรวจสอบ ไม่ใช่ชุดคำตอบสุดท้าย

### แหล่งอ้างอิงและที่มา

- curated:realwor-session
- crates/calc/src/calculus.rs
- crates/calc/src/number.rs
- crates/calc/src/solve.rs; crates/calc/src/polynomial.rs
- crates/calc/src/units.rs
- README.md; Cargo.toml
- crates/astro/src/interpret/


## Body (EN)

### Abstract

This document collects behavior knowledge of practical project tools such as the calculation engine and rule-based interpretation, separating implemented behavior from plans and limits.

### 1. Research questions and scope

- Applied Tools Domain Overview
- Calculus
- Exact Arithmetic
- Polynomial Solving
- Unit Conversion
- Realwor Overview
- Rule-based Interpretation

- How do tools behave on real inputs and outputs?
- What are precision limits and expected errors?
- How should behavior be tested and reported?
- Which documentation reflects code and which is a proposal?

### 2. Method and epistemic status

This document checks source code, CLI commands and example output, records code versions and states calculation limits. It is not medical, financial or legal advice.

This document has epistemic status `empirical` and consolidates 7 topics from underlying notes, each with its own source in the references list.

### 3. Synthesis by topic

#### 1. Applied Tools Domain Overview

Knowledge about practical tools such as calculators and Realwor utilities.

##### Scope
Applied tools documents the behavior of practical tools such as Realwor's `calc` engine and its rule-based interpretation rules. Entries derived from source code describe what the program actually does, not a general theory.

##### How to verify
A tool claim should be checkable against its command or API, example inputs and outputs, expected errors and code version. Separate implemented behavior from planned behavior.

##### Limits
Tools have bounded precision, floating-point and input-format limits. Output from an engine is not medical, financial or legal advice, and documentation must not promise more accuracy than the implementation provides. Related topics: calc entries, rule-based interpretation and provenance.
#### 2. Calculus

Differentiation uses power, product, quotient and chain rules; integration combines elementary rules with adaptive Simpson quadrature.

Indefinite integration covers polynomials, linear arguments, sin/cos/exp/ln/sqrt and linear-substitution forms. Definite integrals use an antiderivative when available or adaptive Simpson quadrature (tolerance 1e-10, depth 24). General symbolic integration (by parts, partial fractions, u-substitution) is not implemented.
#### 3. Exact Arithmetic

Rational arithmetic over i128 for fractions and decimals without binary floating-point error, falling back to f64 when values overflow.

Decimals such as 0.1 + 0.2 are parsed as exact fractions, so the result is exactly 0.3. Results are rendered as exact fractions or decimals as appropriate.
#### 4. Polynomial Solving

Solves univariate polynomial equations with the Rational Root Theorem, the quadratic formula, and Durand–Kerner for degree-three-or-higher polynomials without rational roots.

Reports real, complex, exact and numeric roots, multiplicity, identity and no-solution cases. Systems of equations and trigonometric or logarithmic equations are not solved directly.
#### 5. Unit Conversion

Converts length, mass, time, temperature, area, volume, speed, energy, pressure, digital information and angle.

Supports many aliases such as km, kilometers, sq ft, °C and km per hour, with patterns like "convert 10 km to miles", "10 km in miles" and "how many km in 10 miles". Temperature is an affine conversion; gallon/quart/pint/cup/fl oz are US customary; currencies are not included.
#### 6. Realwor Overview

The Rust workspace that bundles the astrology engines, the calculator and the offline knowledge base.

Workspace members: crates/astro (BaZi, Vedic, Western, Human Design), crates/calc (a WolframAlpha-style calculator), crates/knowledge (knowledge base and search) and crates/cli (the realwor binary). Everything is self-written with no crates.io dependencies.
#### 7. Rule-based Interpretation

Interpretations generated from code tables and fixed conditions, with no AI or external service, so they run offline and repeatably.

Covers BaZi, Vedic, Western, Human Design and a synthesis that only shows themes supported by at least two traditions. Applies to the main charts and to transits, synastry, hdcomposite and hdtransit via --interpret. These are symbolic rules for reflection, not medical, financial or legal advice.

### 4. Discussion and debates

Calculation tools return results according to their model and rounding. Misuse often comes from applying results outside scope or treating numeric precision as correctness of a conclusion.

### 5. Applications

Use it as a reference for tool behavior, CLI tests and user documentation.

### 6. Limits, uncertainty and open questions

Limits come from numeric precision, input formats and domain semantics. Documentation must update when code changes.

### 7. Conclusion

This document collects behavior knowledge of practical project tools such as the calculation engine and rule-based interpretation, separating implemented behavior from plans and limits. This document should be read as a knowledge map for asking questions and designing checks, not as a final set of answers.

### References and sources

- curated:realwor-session
- crates/calc/src/calculus.rs
- crates/calc/src/number.rs
- crates/calc/src/solve.rs; crates/calc/src/polynomial.rs
- crates/calc/src/units.rs
- README.md; Cargo.toml
- crates/astro/src/interpret/

