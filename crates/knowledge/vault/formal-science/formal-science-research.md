---
id: "formal-science-research"
category: "formal-science"
domain: "formal-science"
entry_type: "domain-overview"
title_th: "งานวิจัยรวม: วิทยาศาสตร์เชิงรูปแบบ"
title_en: "Research Synthesis: Formal Science"
aliases:
  - "formal-science"
  - "Formal Science"
  - "วิทยาศาสตร์เชิงรูปแบบ"
tags:
  - "research"
  - "domain-overview"
  - "formal-science"
  - "synthesis"
epistemic: formal
confidence: medium
source: "curated:realwor-session"
last_reviewed: "2026-12-16"
related_ids:
  - "empirical-science-research"
  - "computing-research"
contradicts: []
version: 1
---

## Summary (TH)

เอกสารนี้รวมตรรกศาสตร์ คณิตศาสตร์ วิทยาการคอมพิวเตอร์เชิงทฤษฎี และมาตรฐานสัญลักษณ์/timekeeping เข้าเป็นกรอบเดียวของวิทยาศาสตร์เชิงรูปแบบ ซึ่งตรวจความถูกต้องผ่านนิยาม สัจพจน์ และการพิสูจน์ มากกว่าการวัดเชิงประจักษ์ เอกสารนี้รวบรวม 13 หัวข้อหลักจากบันทึกย่อยเป็นบทสังเคราะห์เดียว

## Summary (EN)

This document combines logic, mathematics, theoretical computer science and formal timekeeping standards into one formal-science corpus, where correctness is checked through definitions, axioms and proofs rather than empirical measurement. It consolidates 13 core topics from the underlying notes into one synthesis.

## Body (TH)

### บทคัดย่อ

เอกสารนี้รวมตรรกศาสตร์ คณิตศาสตร์ วิทยาการคอมพิวเตอร์เชิงทฤษฎี และมาตรฐานสัญลักษณ์/timekeeping เข้าเป็นกรอบเดียวของวิทยาศาสตร์เชิงรูปแบบ ซึ่งตรวจความถูกต้องผ่านนิยาม สัจพจน์ และการพิสูจน์ มากกว่าการวัดเชิงประจักษ์

### 1. คำถามวิจัยและขอบเขต

- ภาพรวมวิทยาศาสตร์เชิงรูปแบบ
- มาตราเวลา UTC, UT1 และ ΔT
- Julian Day
- ความวิบัติทางตรรกะ
- วิธีพิสูจน์ทางคณิตศาสตร์
- ตรรกศาสตร์เชิงประพจน์
- ตัวบอกปริมาณและตรรกศาสตร์ภาคแสดง
- ความสมเหตุสมผลและความถูกต้อง
- อนุพันธ์ (Derivative)
- ปริพันธ์ (Integral)
- พีชคณิตเชิงเส้น (Linear Algebra)
- ความน่าจะเป็นและทฤษฎีเบย์
- สถิติ (Statistics)

- ความจริงในระบบรูปนัยต่างจากความจริงเชิงประจักษ์อย่างไร
- การพิสูจน์แบบใดเหมาะกับข้อความแบบใด
- ตัวบอกปริมาณและลำดับของมันเปลี่ยนความหมายอย่างไร
- การนำแบบจำลองรูปนัยไปใช้กับโลกจริงต้องมีสมมติฐานอะไร

### 2. ระเบียบวิธีและสถานะทางญาณวิทยา

เอกสารนี้เป็นการสังเคราะห์นิยาม ตัวอย่าง และข้อจำกัดของระบบรูปนัย โดยตรวจความสอดคล้องภายใน การอ้างเหตุผล และการพิสูจน์เป็นหลัก เราแยกความถูกต้องตามแบบจำลองออกจากการนำไปใช้กับโลกจริง และบันทึกว่าข้อความใดเป็นข้อตกลงเชิงสัญลักษณ์

เอกสารนี้มีสถานะ epistemic: `formal` และรวม 13 หัวข้อจากบันทึกย่อย โดยแต่ละหัวข้อมีแหล่งที่มาของตัวเองอยู่ในรายการอ้างอิงท้ายเอกสาร

### 3. ผลการสังเคราะห์ตามหัวข้อ

#### 1. ภาพรวมวิทยาศาสตร์เชิงรูปแบบ

ความรู้ด้านคณิตศาสตร์ ตรรกะ และระบบรูปนัยที่ตรวจสอบได้ด้วยนิยามและการพิสูจน์

##### ลักษณะของวิทยาศาสตร์เชิงรูปแบบ
วิทยาศาสตร์เชิงรูปแบบตรวจสอบข้อความด้วยนิยาม สัจพจน์ และกฎการอนุมาน มากกว่าการวัดเชิงประจักษ์ โดเมนนี้รวมคณิตศาสตร์ ตรรกะ วิทยาการคอมพิวเตอร์เชิงทฤษฎี และมาตรฐานสัญลักษณ์ เช่น มาตราเวลาหรือนิยามของวันที่ Julian Day ความถูกต้องของข้อความจึงหมายถึงความสอดคล้องภายในระบบ ไม่ใช่ความจริงของโลกโดยตรง

##### การตรวจสอบ
ในระบบรูปนัยต้องระบุ (1) ภาษาและนิยาม (2) สัจพจน์/สมมติฐาน (3) กฎการพิสูจน์ (4) ขอบเขตของสิ่งที่พิสูจน์ และ (5) ตัวอย่างค้านเมื่อข้อความไม่ได้เป็นจริงทุกกรณี การพิสูจน์ที่ถูกต้องต้องตรวจย้อนกลับได้ทุกขั้นตอน และแยกความต่างระหว่าง "จริงในแบบจำลอง" กับ "จริงในโลก" การพิสูจน์โดย contradiction หรือ induction ต้องมีฐานและสมมติฐานที่ชัดเจน

##### ข้อจำกัดและการประยุกต์
ระบบรูปนัยไม่สามารถกำหนดได้เองว่าควรเลือกสัจพจน์หรือแบบจำลองใดมาใช้กับโลกจริง การนำไปใช้จึงต้องมีการตีความและตรวจสอบกับข้อมูล ตัวอย่างเช่น นิยามมาตราเวลาเลือกอ้างอิงตามวัตถุประสงค์ ขณะที่ทฤษฎีบททางคณิตศาสตร์เป็นจริงตามนิยามแต่ไม่บอกว่าจักรวาลใช้คณิตศาสตร์นั้นหรือไม่ หัวข้อที่เกี่ยวข้อง ได้แก่ ตรรกะ การพิสูจน์ มาตราเวลา และแคลคูลัส
#### 2. มาตราเวลา UTC, UT1 และ ΔT

UTC เป็นเวลาพลเมืองที่มีวินาทีอธิกสุรทิน UT1 ตามการหมุนของโลก และ ΔT คือผลต่างกับเวลาอะตอม

##### มาตราเวลาที่ต่างกัน
UTC เป็นเวลาพลเมืองที่อิงเวลาอะตอมและปรับด้วยวินาทีอธิกสุรทินเพื่อใกล้กับ UT1 ซึ่งสะท้อนการหมุนของโลกจริง TT/TDB เป็นมาตราเวลาที่ใช้ในแบบจำลองดาราศาสตร์ และ ΔT = TT − UT1 ประมาณไม่กี่วินาทีในปัจจุบัน

##### ทำไมต้องสนใจ
โลกหมุนไม่สม่ำเสมอและช้าลงช้า ๆ ค่า ΔT ในอดีตจึงต่างจากปัจจุบัน การคำนวณตำแหน่งดาวหรือจุดสุริยวิถีย้อนหลังหลายศตวรรษต้องใช้ตาราง ΔT ไม่ใช่ค่าคงที่เดียว

##### ข้อจำกัด
UTC ไม่ได้กำหนดโดยการหมุนของโลกโดยตรง และ leap second ถูกตัดสินตามประกาศระหว่างประเทศ นิยามของ UTC/UT1/TT จึงเป็นข้อตกลงร่วมกับข้อมูลจากการสังเกต ไม่ใช่คำอธิบายเดียวของเวลาในจักรวาล
#### 3. Julian Day

หน่วยเวลาต่อเนื่องที่นับจากเที่ยงวัน UTC ใช้เป็นแกนกลางร่วมกันของทุกเอนจินดาราศาสตร์

Moment แปลงวันที่และเวลาท้องถิ่นกับ UTC offset คงที่เป็น Julian Day (UT) และดาราศาสตร์ทุกส่วน เช่น ตำแหน่งดาว จุดอายนางศ์ และการหาช่วงทศา ล้วนคำนวณบน JD การแปลงใช้จำนวนวันแบบต่อเนื่องไม่สนใจ DST หรือวินาทีอธิกสุรทิน
#### 4. ความวิบัติทางตรรกะ

รูปแบบการให้เหตุผลที่ผิดพลาด เช่น ad hominem, straw man, false dilemma และ circular reasoning

##### ประเภทของความวิบัติ
ความวิบัติทางตรรกะคือรูปแบบการอ้างเหตุผลที่ทำให้ข้อสรุปดูน่าเชื่อทั้งที่เหตุผลไม่พอ แบ่งกว้าง ๆ เป็นความวิบัติเชิงรูปนัย เช่น การยืนยันผลตามหลัง (affirming the consequent) และความวิบัติเชิงอรูปนัย เช่น ad hominem, straw man, false dilemma, appeal to authority, circular reasoning

##### ตัวอย่างที่พบบ่อย
- ad hominem: โจมตีผู้พูดแทนข้ออ้าง
- straw man: บิดข้ออ้างของอีกฝ่ายให้อ่อนลงแล้วโต้
- false dilemma: เสนอทางเลือกเพียงสองทางทั้งที่มีทางอื่น
- appeal to authority: อ้างผู้เชี่ยวชาญโดยไม่ตรวจหลักฐานหรือขอบเขตความเชี่ยวชาญ
- circular reasoning: ข้อสรุปถูกใช้เป็นข้อตั้งของตัวเอง

##### รับมือ
ระบุข้อสรุปและข้อตั้งให้ชัด ตรวจว่าข้อสรุปตามจริงหรือไม่ แยกข้อเท็จของข้อตั้งออกจากรูปแบบที่ไม่สมเหตุสมผล และระวังอคติยืนยัน (confirmation bias) ที่ทำให้เลือกหลักฐานฝ่ายเดียว
#### 5. วิธีพิสูจน์ทางคณิตศาสตร์

ชุดวิธีพิสูจน์พื้นฐาน เช่น direct, contrapositive, contradiction, induction และ case analysis

##### เป้าหมายของการพิสูจน์
การพิสูจน์คือนิยามของข้อความว่าจริงภายใต้ระบบที่กำหนด ต้องเริ่มจากข้อที่ให้ไว้ ใช้กฎที่ยอมรับได้ทีละขั้น และจบที่ข้อความที่ต้องการพิสูจน์ วิธีที่ใช้บ่อย ได้แก่ direct proof, contrapositive, proof by contradiction, proof by cases, induction และ counterexample

##### เลือกวิธีให้เหมาะ
ถ้าข้อความอยู่ในรูป P → Q ให้เริ่มสมมติ P และพยายามได้ Q ถ้าได้ง่ายกว่า ให้พิสูจน์ contrapositive ¬Q → ¬P; ถ้าสมมติ ¬Q แล้วขัดแย้งกันเอง ใช้ข้อขัดแย้ง (contradiction) ข้อความ universal สามารถพิสูจน์ด้วย induction เมื่อมีโครงสร้างเวียนเกิด ข้อความ existential ใช้การสร้างตัวอย่าง (witness) และข้อความ universal ที่เป็นเท็จใช้ counterexample หนึ่งตัว

##### ข้อควรระวัง
อย่าใช้ข้อความที่กำลังจะพิสูจน์เป็นขั้นตอนย่อย ระวังการหารด้วยศูนย์ การยกกำลังสองทั้งสองข้างที่อาจสูญเสียเงื่อนไขเครื่องหมาย และ induction ที่ขาด base case หรือสมมติฐาน induction ต้องเขียนขั้นตอนให้ผู้อื่นตรวจได้ว่าใช้ข้อใดและเพราะเหตุใด
#### 6. ตรรกศาสตร์เชิงประพจน์

ระบบตรรกะที่ศึกษาค่าความจริงของประพจน์และตัวเชื่อมและ หรือ ไม่ใช่ และ implication

##### โครงสร้างพื้นฐาน
ตรรกศาสตร์เชิงประพจน์ศึกษาข้อความที่รับค่าความจริงจริงหรือเท็จ และตัวเชื่อมพื้นฐาน ได้แก่ ไม่ (¬), และ (∧), หรือ (∨), ถ้า...แล้ว (→) และ ก็ต่อเมื่อ (↔)

##### ตารางค่าความจริงและความสมเหตุสมผล
ตารางค่าความจริงแจกแจงค่าความจริงของประพจน์พื้นฐานทุกกรณี สูตรที่เป็นจริงทุกกรณีเรียกว่า tautology สูตรที่เท็จทุกกรณีเรียกว่า contradiction ส่วนสูตรที่ค่าความจริงขึ้นกับกรณีเรียกว่า contingent สูตรสองสูตรสมมูลกันเมื่อคอลัมน์ตรงกันทุกแถว การอ้างเหตุผล valid เมื่อไม่มีแถวที่ข้อตั้งทุกข้อจริงแต่ข้อสรุปเท็จ

##### ข้อจำกัด
ตรรกศาสตร์เชิงประพจน์ไม่สามารถแสดงโครงสร้างภายในประโยค เช่น ตัวบอกปริมาณหรือความสัมพันธ์ระหว่างวัตถุ ต้องใช้ตรรกศาสตร์ภาคแสดงหรือลำดับหนึ่ง นอกจากนี้การแปลงข้อโต้แย้งจริงเป็นสูตรยังต้องระบุข้อตั้งที่ซ่อนอยู่และตีความภาษาให้ชัด หัวข้อที่เกี่ยวข้อง: ตัวบอกปริมาณ ความสมเหตุสมผล
#### 7. ตัวบอกปริมาณและตรรกศาสตร์ภาคแสดง

ตรรกศาสตร์ลำดับหนึ่งใช้ ∀ และ ∃ กับภาคแสดงและโดเมนของวัตถุ

##### ตัวบอกปริมาณ
ตรรกศาสตร์ภาคแสดงเพิ่มตัวบอกปริมาณ ∀ (สำหรับทุกค่า) และ ∃ (มีอย่างน้อยหนึ่งค่า) พร้อมภาคแสดงที่อธิบายสมบัติหรือความสัมพันธ์ของวัตถุในโดเมนหนึ่ง ๆ การแปลประโยคภาษาธรรมชาติให้เป็นสูตรต้องระบุโดเมนและนิยามให้ชัด

##### ขอบเขตและลำดับตัวบอกปริมาณ
ลำดับของตัวบอกปริมาณเปลี่ยนความหมาย: "สำหรับทุก x มี y" (∀x∃y) อ่อนกว่า "มี y ตัวเดียวที่ใช้ได้กับทุก x" (∃y∀x) ขอบเขตของตัวแปร ตัวแปรอิสระ/ตัวแปรผูก และกฎการนิเสธมีความสำคัญ การนิเสธ ∀x P(x) ได้ ∃x ¬P(x) ไม่ใช่ ∀x ¬P(x) และการนิเสธ ∃x P(x) ได้ ∀x ¬P(x)

##### การพิสูจน์และการใช้
การพิสูจน์ ∀x P(x) ต้องแสดง P กับสมาชิกใด ๆ ที่กำหนดให้ (arbitrary element) ส่วนการหักล้างใช้ตัวอย่างค้านหนึ่งตัว การพิสูจน์ ∃x P(x) ใช้การยกตัวอย่าง witness หนึ่งตัว ตรรกศาสตร์ลำดับหนึ่งไม่สามารถแสดงสมบัติลำดับสูง เช่น "สำหรับทุกสมบัติ" ได้โดยไม่ขยายระบบ หัวข้อที่เกี่ยวข้อง: ตรรกศาสตร์เชิงประพจน์ วิธีพิสูจน์
#### 8. ความสมเหตุสมผลและความถูกต้อง

การอ้างเหตุผล valid เมื่อข้อสรุปตามจากข้อตั้งเสมอ และ sound เมื่อ valid plus ข้อตั้งจริง

##### ความต่างที่สำคัญ
การอ้างเหตุผล valid เมื่อไม่มีโลกที่เป็นไปได้ที่ข้อตั้งทุกข้อจริงแต่ข้อสรุปเท็จ นั่นคือข้อสรุปตามจากข้อตั้งเสมอ ส่วน sound ต้อง valid และข้อตั้งทุกข้อต้องจริงด้วย ดังนั้นข้อความที่ sound จะจริงตามความจริง

##### ตัวอย่าง
ข้อความ "มนุษย์ทุกคนตายได้ โสกราตีสเป็นมนุษย์ ดังนั้นโสกราตีสตายได้" valid และถ้าข้อตั้งจริงก็ sound ข้อความ "แมวทุกตัวเป็นสัตว์เลื้อยคลาน สิ่งนี้เป็นแมว ดังนั้นสิ่งนี้เป็นสัตว์เลื้อยคลาน" valid แต่ไม่ sound เพราะข้อตั้งเท็จ ความสมเหตุสมผลขึ้นกับรูปแบบ ส่วนความถูกต้องต้องมีข้อตั้งจริงด้วย

##### ทำไมต้องแยก
ผู้คนมักปฏิเสธข้อความ valid โดยโจมตีข้อตั้ง หรือยอมรับข้อความ invalid เพราะข้อสรุปฟังดูถูกต้อง ในงานวิจัยควรแยก (1) รูปแบบการอนุมาน (2) ความจริงเชิงประจักษ์ของข้อตั้ง และ (3) ความไม่แน่นอนของการวัด ตรรกศาสตร์ให้ข้อตั้งเองไม่ได้ หัวข้อที่เกี่ยวข้อง: วิธีพิสูจน์ ความวิบัติทางตรรกะ
#### 9. อนุพันธ์ (Derivative)

อัตราการเปลี่ยนแปลงขณะหนึ่งของฟังก์ชัน เท่ากับความชันของเส้นสัมผัส

นิยาม f′(x) = lim_{h→0} (f(x+h) − f(x)) / h กฎที่ใช้บ่อย: power rule d/dx xⁿ = n·xⁿ⁻¹, product rule, quotient rule และ chain rule d/dx f(g(x)) = f′(g(x))·g′(x) ใช้หาความเร็ว ความชัน และ gradient ใน optimization และ machine learning
#### 10. ปริพันธ์ (Integral)

ปริพันธ์คือการสะสมปริมาณต่อเนื่อง เช่น พื้นที่ใต้กราฟ และเป็นปฏิบัติการผกผันของการหาอนุพันธ์

ปริพันธ์ไม่จำกัดเขต ∫f(x) dx = F(x) + C เมื่อ F′ = f ปริพันธ์จำกัดเขต ∫ₐᵇ f(x) dx = F(b) − F(a) ตามทฤษฎีบทมูลฐานของแคลคูลัส ใช้คำนวณพื้นที่ ปริมาตร งาน และความน่าจะเป็น เมื่อหาตัวต้านอนุพันธ์ไม่ได้ใช้ Riemann sum หรือวิธีเชิงตัวเลขเช่น adaptive Simpson
#### 11. พีชคณิตเชิงเส้น (Linear Algebra)

ศึกษาเวกเตอร์ เมทริกซ์ และการแปลงเชิงเส้น รวมถึงค่าลักษณะเฉพาะและเวกเตอร์เฉพาะ เป็นพื้นฐานของกราฟิกและ machine learning

หัวข้อสำคัญ: vector, vector space, matrix multiplication, determinant, rank, inverse, dot product, orthogonality, eigenvalue/eigenvector และ singular value decomposition (SVD) ใช้แทนข้อมูลเป็นเวกเตอร์ใน embedding การลดมิติ (PCA) และการแก้ระบบสมการเชิงเส้น
#### 12. ความน่าจะเป็นและทฤษฎีเบย์

หลักการของความน่าจะเป็น การแจกแจง ความเป็นอิสระ ความน่าจะเป็นมีเงื่อนไข และการปรับความเชื่อด้วยทฤษฎีเบย์

ความน่าจะเป็นของเหตุการณ์ A มีค่า 0 ≤ P(A) ≤ 1 และ P(Ω) = 1 เหตุการณ์อิสระ: P(A∩B) = P(A)·P(B) ความน่าจะเป็นมีเงื่อนไข P(A|B) = P(A∩B)/P(B) ทฤษฎีเบย์ P(A|B) = P(B|A)·P(A)/P(B) ใช้ปรับความเชื่อเมื่อมีหลักฐานใหม่ ระวัง base rate และ selection bias ค่าคาดหมาย E[X] คือค่าเฉลี่ยถ่วงน้ำหนักความน่าจะเป็น
#### 13. สถิติ (Statistics)

การเก็บ สรุป และตีความข้อมูล พร้อมแนวคิดการแจกแจง ความแปรปรวน และการอนุมาน

ค่ากลาง: mean (ค่าเฉลี่ย), median (มัธยฐาน), mode (ฐานนิยม) การกระจาย: variance, standard deviation แจกแจงปกติ (normal distribution) มีรูปกระดิ่ง และทฤษฎีบทขีดจำกัดกลางกล่าวว่าค่าเฉลี่ยตัวอย่างเข้าใกล้การแจกแจงปกติเมื่อขนาดตัวอย่างโตขึ้น สหสัมพันธ์ (correlation) ไม่ได้แปลว่าเป็นเหตุเป็นผล (causation) และ p-value ต้องตีความร่วมกับขนาดตัวอย่างและ effect size

### 4. การอภิปรายและข้อถกเถียง

ระบบรูปนัยให้ความชัดเจนและตรวจสอบย้อนหลังได้ แต่ไม่สามารถเลือกเองได้ว่าสัจพจน์ใดเหมาะกับโลกจริง การประยุกต์จึงต้องมีการตีความ ทดสอบกับข้อมูล และระบุขอบเขต ข้อความที่พิสูจน์ได้ไม่ได้แปลว่าข้อความนั้นบรรยายจักรวาลจริงโดยอัตโนมัติ

### 5. การนำไปใช้

ใช้กับงานที่ต้องการความแม่นยำของนิยาม การออกแบบอัลกอริทึม การพิสูจน์ความถูกต้อง และการสื่อสารมาตรฐาน เช่น การเข้ารหัสเวลา การคำนวณ และการวิเคราะห์ข้อโต้แย้ง

### 6. ข้อจำกัด ความไม่แน่นอน และคำถามที่ยังเปิดอยู่

ข้อจำกัดคือช่องว่างระหว่างแบบจำลองรูปนัยกับบริบทจริง ความซับซ้อนของการพิสูจน์ และความต้องการนิยามที่ชัดเจน เอกสารนี้ไม่ใช่ตำราครบถ้วนของคณิตศาสตร์หรือตรรกศาสตร์ทุกสาขา

### 7. สรุป

เอกสารนี้รวมตรรกศาสตร์ คณิตศาสตร์ วิทยาการคอมพิวเตอร์เชิงทฤษฎี และมาตรฐานสัญลักษณ์/timekeeping เข้าเป็นกรอบเดียวของวิทยาศาสตร์เชิงรูปแบบ ซึ่งตรวจความถูกต้องผ่านนิยาม สัจพจน์ และการพิสูจน์ มากกว่าการวัดเชิงประจักษ์ เอกสารนี้ควรถูกอ่านเป็นแผนที่ความรู้สำหรับตั้งคำถามและออกแบบการตรวจสอบ ไม่ใช่ชุดคำตอบสุดท้าย

### แหล่งอ้างอิงและที่มา

- curated:realwor-session
- ITU-R TF.460; Meeus, Astronomical Algorithms (2nd ed., 1998)
- Meeus, Astronomical Algorithms (2nd ed., 1998)
- Copi, Introduction to Logic
- Velleman, How to Prove It
- Enderton, A Mathematical Introduction to Logic
- Stewart, Calculus
- Strang, Linear Algebra and Its Applications
- Ross, A First Course in Probability; Bayes (1763)
- Casella & Berger, Statistical Inference


## Body (EN)

### Abstract

This document combines logic, mathematics, theoretical computer science and formal timekeeping standards into one formal-science corpus, where correctness is checked through definitions, axioms and proofs rather than empirical measurement.

### 1. Research questions and scope

- Formal Science Domain Overview
- Time Scales: UTC, UT1 and Delta T
- Julian Day
- Logical Fallacies
- Proof Methods
- Propositional Logic
- Quantifiers and Predicates
- Validity and Soundness
- Derivative
- Integral
- Linear Algebra
- Probability and Bayes' Theorem
- Statistics

- How does truth in a formal system differ from empirical truth?
- Which proof method suits which kind of claim?
- How do quantifiers and their order change meaning?
- What assumptions are needed to apply a formal model to the real world?

### 2. Method and epistemic status

This synthesis covers definitions, examples and limits of formal systems, emphasizing internal consistency, inference and proof. We separate model-relative correctness from real-world application and label symbolic conventions explicitly.

This document has epistemic status `formal` and consolidates 13 topics from underlying notes, each with its own source in the references list.

### 3. Synthesis by topic

#### 1. Formal Science Domain Overview

Knowledge in mathematics, logic and formal systems checked by definitions and proofs.

##### What formal science is
Formal science verifies statements through definitions, axioms and inference rules rather than empirical measurement. It includes mathematics, logic, theoretical computer science and notation/time standards such as definitions of Julian Day. Correctness means internal consistency inside a formal system, not direct truth about the world.

##### How to check it
A formal treatment should state the language and definitions, the axioms or assumptions, the inference rules, the scope of what is proved, and counterexamples when a universal claim fails. A proof must be checkable step by step, separating truth-in-a-model from truth-in-the-world. Proof by contradiction or induction needs a clear base case and assumptions.

##### Limits and use
A formal system cannot decide by itself which axioms or models apply to reality; application requires interpretation and empirical checks. Definitions such as time scales are chosen for a purpose. A theorem is true relative to its definitions but does not imply the universe adopts that formalism. Related topics: logic, proof methods, time scales and calculus.
#### 2. Time Scales: UTC, UT1 and Delta T

UTC is civil time with leap seconds, UT1 follows Earth rotation, and Delta T is the difference from atomic time.

##### Different time scales
UTC is civil time based on atomic time and adjusted with leap seconds to stay near UT1, which follows Earth's actual rotation. TT/TDB are time scales used in astronomical models, and ΔT = TT − UT1 is on the order of seconds today.

##### Why it matters
Earth's rotation is not perfectly uniform and is slowly changing, so historical ΔT differs from today's value. Computing star or solar-term positions centuries in the past needs a ΔT table, not one constant.

##### Limits
UTC is not defined directly by Earth's rotation; leap seconds are decided by international agreement. UTC, UT1 and TT are conventions informed by measurement, not a single description of universal time.
#### 3. Julian Day

A continuous day count from noon UTC, used as the shared time axis of every astronomy engine.

Moment converts local civil time plus a fixed UTC offset into a Julian Day (UT). Positions, ayanamsa and dasha periods are all computed from the JD. Conversion uses a continuous day count and ignores DST and leap seconds.
#### 4. Logical Fallacies

Common faulty argument patterns such as ad hominem, straw man, false dilemma and circular reasoning.

##### Kinds of fallacies
A logical fallacy is an argument pattern that makes a conclusion look persuasive without adequate support. Formal fallacies include affirming the consequent and denying the antecedent; informal fallacies include ad hominem, straw man, false dilemma, appeal to authority and circular reasoning.

##### Common examples
- ad hominem attacks the speaker instead of the claim;
- straw man weakens the opponent's claim before attacking it;
- false dilemma offers only two options when others exist;
- appeal to authority cites an expert without checking evidence or expertise scope;
- circular reasoning uses the conclusion as its own premise.

##### Countermeasures
State the conclusion and premises explicitly, check whether the conclusion follows, separate false premises from invalid form, and guard against confirmation bias that selects only supportive evidence.
#### 5. Proof Methods

Core proof methods such as direct proof, contrapositive, contradiction, induction and case analysis.

##### Goal of a proof
A proof establishes truth within a formal system by starting from given assumptions, applying accepted rules step by step, and ending at the desired statement. Common methods include direct proof, contrapositive, contradiction, case analysis, induction and counterexample.

##### Choosing a method
For P → Q, assume P and derive Q. If that is awkward, prove the contrapositive ¬Q → ¬P. Assuming ¬Q and reaching a contradiction gives a contradiction proof. Universal claims with recursive structure suit induction. Existential claims need a witness; a false universal claim needs one counterexample.

##### Caution
Never assume the statement being proved. Watch division by zero, squaring that loses sign conditions, and induction missing a base case or the induction hypothesis. Write each step so a reader can check which rule was used and why. Related topics: validity and soundness, quantifiers.
#### 6. Propositional Logic

The logic of propositional truth values, connectives and truth tables.

##### Basic structure
Propositional logic studies statements that are true or false and the connectives NOT, AND, OR, IF-THEN and IF-AND-ONLY-IF. Each formula is built from atomic propositions and a finite set of connectives.

##### Truth tables and validity
A truth table enumerates every valuation of the atomic propositions. A tautology is true under every valuation; a contradiction is false under every valuation; a contingent formula depends on the valuation. Two formulas are logically equivalent when their columns match in every row. Validity of an argument form means there is no valuation where all premises are true and the conclusion is false.

##### Limits
Propositional logic cannot express internal structure inside a simple sentence, such as quantifiers over objects or relations between individuals. That needs predicate or first-order logic. Real arguments also contain informal language and hidden premises, so formalization is a separate skill. Related topics: quantifiers, validity and soundness.
#### 7. Quantifiers and Predicates

First-order logic uses universal and existential quantifiers over a domain of objects and predicates.

##### Quantifiers
Predicate logic adds the universal quantifier ∀ and the existential quantifier ∃, plus predicates describing properties or relations over a domain of objects. Translating natural language into formulas requires an explicit domain and defined predicates.

##### Scope and order
Quantifier order changes meaning: "for every x there exists y" (∀x∃y) is weaker than "there exists a single y that works for every x" (∃y∀x). Scope of a variable, free versus bound variables, and negation rules matter. Negating ∀x P(x) gives ∃x ¬P(x), not ∀x ¬P(x); negating ∃x P(x) gives ∀x ¬P(x).

##### Proof and use
To prove ∀x P(x) one must show P for an arbitrary element; to refute it one counterexample suffices. To prove ∃x P(x) one witness is enough. First-order logic cannot express every higher-order property such as "for every property" without moving to stronger systems. Related topics: propositional logic and proof methods.
#### 8. Validity and Soundness

An argument is valid when the conclusion follows from the premises, and sound when it is valid with true premises.

##### The key distinction
An argument is valid when there is no possible situation in which all premises are true and the conclusion is false: the conclusion follows from the premises. It is sound when it is valid and every premise is actually true. A sound argument therefore has a true conclusion in the actual world.

##### Examples
"All humans are mortal; Socrates is human; therefore Socrates is mortal" is valid. If the premises are true, it is sound. An argument can be valid with false premises: "All cats are reptiles; this is a cat; therefore this is a reptile" is valid but not sound. Validity depends on form; soundness depends on form plus truth of premises.

##### Why the distinction matters
People often reject a valid argument by attacking a premise, or accept an invalid one because the conclusion sounds right. In research, separate (1) inference form, (2) empirical truth of premises, and (3) uncertainty of measurements. Logic cannot supply the premises by itself. Related topics: proof methods, fallacies.
#### 9. Derivative

The instantaneous rate of change of a function, equal to the slope of its tangent line.

Definition: f′(x) = lim_{h→0} (f(x+h) − f(x)) / h. Common rules: power rule d/dx xⁿ = n·xⁿ⁻¹, product rule, quotient rule, and chain rule d/dx f(g(x)) = f′(g(x))·g′(x). Used for velocity, slopes and gradients in optimisation and machine learning.
#### 10. Integral

Integration accumulates a continuous quantity, such as area under a curve, and is the inverse of differentiation.

Indefinite integral: ∫f(x) dx = F(x) + C where F′ = f. Definite integral: ∫ₐᵇ f(x) dx = F(b) − F(a), the Fundamental Theorem of Calculus. Used for area, volume, work and probability. When no antiderivative is found, use Riemann sums or numerical methods such as adaptive Simpson.
#### 11. Linear Algebra

The study of vectors, matrices and linear transformations, including eigenvalues and eigenvectors; a foundation of graphics and machine learning.

Key topics: vectors, vector spaces, matrix multiplication, determinant, rank, inverse, dot product, orthogonality, eigenvalues/eigenvectors and singular value decomposition (SVD). Used for embeddings, dimensionality reduction (PCA) and solving linear systems.
#### 12. Probability and Bayes' Theorem

Probability axioms, distributions, independence, conditional probability and updating beliefs with Bayes' theorem.

An event A has 0 ≤ P(A) ≤ 1 and P(Ω) = 1. Independent events: P(A∩B) = P(A)·P(B). Conditional probability: P(A|B) = P(A∩B)/P(B). Bayes' theorem: P(A|B) = P(B|A)·P(A)/P(B), used to update beliefs with new evidence; watch base rates and selection bias. The expected value E[X] is the probability-weighted average.
#### 13. Statistics

Collecting, summarising and interpreting data, with distributions, variability and inference.

Central tendency: mean, median, mode. Spread: variance and standard deviation. The normal distribution is bell-shaped, and the central limit theorem says sample means approach normality as sample size grows. Correlation does not imply causation, and a p-value must be read together with sample size and effect size.

### 4. Discussion and debates

Formal systems give clarity and checkability but cannot choose by themselves which axioms fit reality. Application needs interpretation, checks against data and explicit scope. A provable statement does not automatically describe the actual universe.

### 5. Applications

Use it for precise definitions, algorithm design, correctness proofs and standards communication such as time encoding, computation and argument analysis.

### 6. Limits, uncertainty and open questions

Limits are the gap between formal models and real context, proof complexity, and the need for precise definitions. This document is not a complete textbook of all mathematics or logic.

### 7. Conclusion

This document combines logic, mathematics, theoretical computer science and formal timekeeping standards into one formal-science corpus, where correctness is checked through definitions, axioms and proofs rather than empirical measurement. This document should be read as a knowledge map for asking questions and designing checks, not as a final set of answers.

### References and sources

- curated:realwor-session
- ITU-R TF.460; Meeus, Astronomical Algorithms (2nd ed., 1998)
- Meeus, Astronomical Algorithms (2nd ed., 1998)
- Copi, Introduction to Logic
- Velleman, How to Prove It
- Enderton, A Mathematical Introduction to Logic
- Stewart, Calculus
- Strang, Linear Algebra and Its Applications
- Ross, A First Course in Probability; Bayes (1763)
- Casella & Berger, Statistical Inference

