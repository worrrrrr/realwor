---
id: "computing-research"
category: "computing"
domain: "computing"
entry_type: "domain-overview"
title_th: "งานวิจัยรวม: วิทยาการคอมพิวเตอร์และระบบ"
title_en: "Research Synthesis: Computing and Systems"
aliases:
  - "computing"
  - "Computing and Systems"
  - "วิทยาการคอมพิวเตอร์และระบบ"
tags:
  - "research"
  - "domain-overview"
  - "computing"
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

เอกสารนี้สังเคราะห์ทฤษฎีและหลักการด้านอัลกอริทึม โครงสร้างข้อมูล ซอฟต์แวร์ ระบบข้อมูล และ AI/ML โดยเน้นการออกแบบที่ตรวจสอบได้ การวัดประสิทธิภาพ และการจัดการความซับซ้อนในระบบจริง เอกสารนี้รวบรวม 25 หัวข้อหลักจากบันทึกย่อยเป็นบทสังเคราะห์เดียว

## Summary (EN)

This document synthesizes algorithm theory, data structures, software, data systems and AI/ML, emphasizing verifiable design, measured performance and managing complexity in real systems. It consolidates 25 core topics from the underlying notes into one synthesis.

## Body (TH)

### บทคัดย่อ

เอกสารนี้สังเคราะห์ทฤษฎีและหลักการด้านอัลกอริทึม โครงสร้างข้อมูล ซอฟต์แวร์ ระบบข้อมูล และ AI/ML โดยเน้นการออกแบบที่ตรวจสอบได้ การวัดประสิทธิภาพ และการจัดการความซับซ้อนในระบบจริง

### 1. คำถามวิจัยและขอบเขต

- ภาพรวมวิทยาการคำนวณ
- การประเมินผลโมเดล
- โมเดลภาษาขนาดใหญ่ (LLM)
- แมชชีนเลิร์นนิง (Machine Learning)
- โครงข่ายประสาทเทียม (Neural Network)
- Overfitting และ Underfitting
- RAG (Retrieval-Augmented Generation)
- การเรียนรู้แบบเสริมกำลัง (Reinforcement Learning)
- การเรียนรู้แบบมีผู้สอน (Supervised Learning)
- Transformer และ Attention
- การเรียนรู้แบบไม่มีผู้สอน (Unsupervised Learning)
- อัลกอริทึม (Algorithm)
- Big-O และความซับซ้อน
- โครงสร้างข้อมูล (Data Structures)
- การเรียกซ้ำ (Recursion)
- ออกแบบ CLI
- การจัดการข้อผิดพลาด
- ลำดับงาน Git
- Ownership และ Borrowing ใน Rust
- การทดสอบซอฟต์แวร์
- Event Sourcing และ Event Log
- File Locking กับ Optimistic Concurrency
- ดัชนีค้นหาแบบ Full-Text (FTS)
- SQL และการสืบค้นเชิงสัมพันธ์
- เวลาและ UTC Offset

- อัลกอริทึมและโครงสร้างข้อมูลใดเหมาะกับภาระงานจริง
- จะพิสูจน์และทดสอบความถูกต้องของซอฟต์แวร์อย่างไร
- ระบบข้อมูลควรรักษาความสอดคล้องและตรวจสอบย้อนหลังอย่างไร
- ดัชนีค้นหาและแบบจำลองข้อมูลมีข้อจำกัดใด

### 2. ระเบียบวิธีและสถานะทางญาณวิทยา

เอกสารนี้สังเคราะห์จากบันทึกด้านทฤษฎีและวิศวกรรม โดยแยกข้อความเชิงรูปแบบ (complexity, correctness) ออกจากข้อความเชิงประจักษ์ (benchmark, incident, behavior) ใช้การทดสอบ การวัด profil และการวิเคราะห์ assumptions เป็นเครื่องมือตรวจสอบ

เอกสารนี้มีสถานะ epistemic: `empirical` และรวม 25 หัวข้อจากบันทึกย่อย โดยแต่ละหัวข้อมีแหล่งที่มาของตัวเองอยู่ในรายการอ้างอิงท้ายเอกสาร

### 3. ผลการสังเคราะห์ตามหัวข้อ

#### 1. ภาพรวมวิทยาการคำนวณ

ความรู้เรื่องอัลกอริทึม ข้อมูล ซอฟต์แวร์ ระบบ และ AI/ML ในฐานะสาขาการคำนวณ

##### ขอบเขตของ computing
Computing ครอบคลุมทฤษฎีอัลกอริทึม โครงสร้างข้อมูล ภาษาการเขียนโปรแกรม ระบบปฏิบัติการ ฐานข้อมูล เครือข่าย และ AI/ML. โดเมนนี้มีทั้งส่วนที่เป็น formal (ความซับซ้อน การพิสูจน์ความถูกต้อง) และส่วนที่เป็นเชิงประจักษ์ (การทดสอบประสิทธิภาพ พฤติกรรมระบบจริง การออกแบบซอฟต์แวร์) จึงต้องระบุประเภทของข้ออ้างให้ชัด

##### วิธีวิจัยและวิศวกรรม
การออกแบบระบบควรเริ่มจากข้อกำหนดและ invariant แล้วจึงเลือกโครงสร้างข้อมูล/อัลกอริทึมที่เหมาะกับภาระงาน วัดด้วย benchmark และ profiling แทนการเดา ตรวจสอบความถูกต้องด้วย test, property test และ formal reasoning ในส่วนที่สำคัญ ระบบข้อมูลต้องคำนึงถึง consistency, concurrency, recovery และ audit log

##### ข้อจำกัด
 asymptotic complexity ไม่ได้บอกประสิทธิภาพจริงทุกกรณี เพราะค่าคงที่ cache และ I/O มีผลมาก benchmark อาจไม่ทนต่อการเปลี่ยนแปลงสภาพแวดล้อม
#### 2. การประเมินผลโมเดล

ชุดตัวชี้วัดและวิธีทดสอบเพื่อดูว่าโมเดลทำงานได้ดีเพียงใดกับข้อมูลใหม่

classification ใช้ accuracy, precision, recall, F1, confusion matrix และ ROC-AUC regression ใช้ MAE, MSE, RMSE ควรแยก train/validation/test และใช้ cross-validation เมื่อข้อมูลน้อย เปรียบเทียบกับ baseline และระวัง benchmark contamination สำหรับ LLM ต้องประเมินทั้งความถูกต้อง ความปลอดภัย และคุณภาพคำตอบ
#### 3. โมเดลภาษาขนาดใหญ่ (LLM)

แบบจำลองภาษาที่ฝึกกับข้อความขนาดใหญ่เพื่อทำนายโทเคนถัดไป และปรับให้ทำตามคำสั่งหรือสนทนาได้

โดยทั่วไปเริ่มจากการ pretrain บนข้อความจำนวนมาก จากนั้นทำ instruction tuning หรือ RLHF ให้เป็นผู้ช่วย โมเดลสร้างข้อความทีละโทเคนจาก prompt ภายใน context window คำตอบอาจดูมั่นใจแต่ผิด (hallucination) จึงควรตรวจสอบข้อเท็จจริงหรือค้นข้อมูลเพิ่ม และไม่ควรถือว่าโมเดล "เข้าใจ" แบบมนุษย์โดยอัตโนมัติ
#### 4. แมชชีนเลิร์นนิง (Machine Learning)

สาขาของ AI ที่ให้คอมพิวเตอร์เรียนรู้รูปแบบจากข้อมูลแทนการเขียนกฎตายตัว

องค์ประกอบหลักคือข้อมูล ฟีเจอร์ (feature) ป้ายกำกับ (label) โมเดล ฟังก์ชันความสูญเสีย (loss) การฝึก (training) และการทำงานกับข้อมูลใหม่ (generalization) แบ่งเป็น supervised, unsupervised และ reinforcement learning และประเมินด้วยข้อมูล validation/test ที่ไม่เคยเห็นระหว่างฝึก
#### 5. โครงข่ายประสาทเทียม (Neural Network)

แบบจำลองหลายชั้นที่เรียนรู้จากข้อมูลด้วยน้ำหนัก การเชื่อมต่อ และการปรับค่าด้วย gradient descent

โครงข่ายมีชั้น input, hidden และ output แต่ละโหนดคำนวณผลรวมถ่วงน้ำหนักของอินพุตบวก bias แล้วผ่านฟังก์ชันเปิดใช้งาน เช่น ReLU, sigmoid, tanh หรือ softmax การฝึกใช้ loss และ backpropagation เพื่อคำนวณเกรเดียนต์ แล้วปรับน้ำหนักด้วย gradient descent หลายชั้นมากเรียกว่า deep learning
#### 6. Overfitting และ Underfitting

Overfitting คือโมเดลจำข้อมูลฝึกมากเกินไปจนแย่กับข้อมูลใหม่ ส่วน underfitting คือโมเดลง่ายเกินไปจนไม่จับรูปแบบ

Overfitting แสดงเป็นช่องว่างระหว่างผลฝึกกับผลทดสอบสูง และแก้ได้ด้วยข้อมูลเพิ่ม regularization (L1/L2), dropout, early stopping หรือ data augmentation ส่วน underfitting คือทั้งผลฝึกและผลทดสอบแย่ ต้องเพิ่มความซับซ้อนหรือฟีเจอร์ แนวคิดนี้คือ trade-off ระหว่าง bias กับ variance
#### 7. RAG (Retrieval-Augmented Generation)

เทคนิคให้ LLM ค้นเอกสารที่เกี่ยวข้องก่อนตอบ เพื่อลดการเดาและอ้างอิงแหล่งที่มาได้

ไปป์ไลน์: แบ่งเอกสารเป็นชิ้น (chunk) แปลงเป็น embedding เก็บใน vector index แปลงคำถามเป็น embedding ค้นชิ้นที่ใกล้ที่สุด (อาจ rerank) แล้วใส่ใน prompt ให้โมเดลตอบโดยอิงข้อมูลและอ้างแหล่งที่มา RAG ลด hallucination แต่ไม่ได้กำจัดหมด และ chunking หรือ retrieval ที่ไม่ดีทำให้ได้คำตอบผิด คลังนี้เป็นการค้นด้วยคำสำคัญ ไม่ใช่ vector store
#### 8. การเรียนรู้แบบเสริมกำลัง (Reinforcement Learning)

เอเจนต์เรียนรู้การกระทำจากปฏิสัมพันธ์กับสภาพแวดล้อม โดยรับรางวัลและปรับนโยบายเพื่อผลตอบแทนระยะยาว

เอเจนต์เลือกการกระทำในสภาพแวดล้อมที่ให้สถานะและรางวัล เป้าหมายคือค้นหานโยบาย (policy) ที่ทำผลตอบแทนรวมสูงสุด แนวคิดสำคัญ: exploration vs exploitation, value function, Q-learning และ policy gradient ใช้ในเกม ระบบควบคุม และหุ่นยนต์
#### 9. การเรียนรู้แบบมีผู้สอน (Supervised Learning)

การเรียนรู้จากตัวอย่างที่มีคำตอบกำกับ (label) เพื่อจำแนกประเภทหรือทำนายค่าต่อเนื่อง

ข้อมูลฝึกมีอินพุต (feature) และคำตอบที่ถูกต้อง (label) เช่น ป้ายประเภทหรือค่าตัวเลข โมเดลเรียนรู้ฟังก์ชันทำนายจากข้อมูลฝึก การจำแนกประเภททำนาย label แบบไม่ต่อเนื่อง เช่น สแปม/ไม่สแปม ส่วนการถดถอยทำนายค่าต่อเนื่อง เช่น ราคาหรืออุณหภูมิ การฝึกลด loss ระหว่างคำทำนายกับ label และตรวจผลบนข้อมูลทดสอบที่มองไม่เห็น ตัวอย่าง: กรองอีเมล จำแนกรูปภาพ ทำนายราคา
#### 10. Transformer และ Attention

สถาปัตยกรรมที่ใช้ self-attention เป็นหลัก กลายเป็นพื้นฐานของโมเดลภาษาและ LLM สมัยใหม่

Transformer เปิดตัวในปี 2017 (Attention Is All You Need) แทนที่ recurrent layers ด้วย multi-head self-attention ซึ่งให้น้ำหนักความเกี่ยวข้องระหว่าง token ทุกคู่ เพิ่ม positional encoding เพื่อรู้ลำดับ มี residual connection, layer norm และ feed-forward network ในแต่ละบล็อก ทำให้ฝึกแบบขนานได้ดี จุดเปิดทางให้ BERT และ GPT
#### 11. การเรียนรู้แบบไม่มีผู้สอน (Unsupervised Learning)

การเรียนรู้โครงสร้างจากข้อมูลที่ไม่มีป้ายกำกับ เช่น การจัดกลุ่ม และการลดมิติ

ไม่มี label ให้เทียบ รูปแบบที่พบบ่อยคือ clustering (k-means, hierarchical clustering) เพื่อจัดกลุ่มข้อมูลคล้ายกัน dimensionality reduction เช่น PCA หรือ t-SNE เพื่อย่อจำนวนมิติและมองภาพ และ anomaly detection การประเมินผลยากกว่า supervised เพราะไม่มีคำตอบที่ถูกต้องตายตัว
#### 12. อัลกอริทึม (Algorithm)

ลำดับขั้นตอนที่ชัดเจนและสิ้นสุดได้เพื่อแก้ปัญหา ต้องถูกต้องและมีประสิทธิภาพ

คุณสมบัติสำคัญของอัลกอริทึมคือความถูกต้อง (correctness) การสิ้นสุด (termination) และประสิทธิภาพ (efficiency) เขียนเป็น pseudocode หรือภาษาโปรแกรมได้ อัลกอริทึมและโครงสร้างข้อมูลมักออกแบบคู่กัน คำว่า algorithm มาจากชื่อ al-Khwarizmi ตัวอย่างคลาสสิก: binary search, merge sort, Dijkstra
#### 13. Big-O และความซับซ้อน

สัญกรณ์ asymptotic ที่อธิบายอัตราการเติบโตของเวลาและหน่วยความจำเมื่อขนาดอินพุตเพิ่ม

O(f(n)) คือขอบเขตบนของการเติบโต โดยไม่สนใจค่าคงที่และพจน์ล่าง ตัวอย่าง: O(1) คงที่, O(log n) binary search, O(n) ผ่านข้อมูลหนึ่งรอบ, O(n log n) merge sort, O(n²) ลูปซ้อน, O(2ⁿ) brute-force subset, O(n!) permutation วิเคราะห์กรณีแย่สุด เฉลี่ย และดีสุด; space complexity วัดหน่วยความจำเพิ่มเติม
#### 14. โครงสร้างข้อมูล (Data Structures)

วิธีจัดระเบียบข้อมูลให้เข้าถึง แทรก ลบ และค้นหาได้อย่างมีประสิทธิภาพ

ตัวอย่าง: array (เข้าถึงตามดัชนี O(1)), dynamic array, linked list, stack (LIFO), queue (FIFO), hash table (ค้นหาเฉลี่ย O(1)), tree (binary search tree, heap, B-tree), graph และ trie ทางเลือกขึ้นกับรูปแบบการใช้งาน เช่น ค้นหา การเรียงลำดับ และข้อจำกัดด้านหน่วยความจำ
#### 15. การเรียกซ้ำ (Recursion)

ฟังก์ชันที่เรียกตัวเองกับปัญหาย่อยที่เล็กลงจนถึงกรณีฐาน (base case)

ต้องมี base case เพื่อหยุด ไม่อย่างนั้นจะเกิด stack overflow ทุกครั้งที่เรียกจะเพิ่มเฟรมใน call stack ตัวอย่าง: factorial, Fibonacci, traversal ของ tree และ divide and conquer การ memoization ช่วยลดการคำนวณซ้ำ และ recursion ทุกแบบเขียนเป็น iteration ได้
#### 16. ออกแบบ CLI

CLI ที่ดีมี help ชัด, exit code สื่อความหมาย, stdout เป็นข้อมูล และ stderr เป็น diagnostic

##### สัญญาระหว่าง CLI กับผู้ใช้
CLI ที่ดีมี interface ที่คาดเดาได้: ชื่อคำสั่งและ flag สม่ำเสมอ, --help อธิบาย usage และตัวอย่าง, exit code 0 เมื่อสำเร็จและไม่เป็น 0 เมื่อล้มเหลว, stdout ส่งข้อมูลเอาต์พุต ส่วน stderr ส่งข้อผิดพลาด/diagnostic และรองรับ -- ต่าง ๆ อย่างชัดเจน

##### หลักการออกแบบ
- ทำคำสั่งให้ composable: อ่าน stdin/ไฟล์ เอาต์พุตเป็น text/JSON ได้
- ค่าเริ่มต้นปลอดภัย และคำสั่งที่ทำลายข้อมูลต้องมี --dry-run หรือการยืนยัน/Scope ชัดเจน
- ข้อผิดพลาดต้องบอกว่าเกิดอะไรกับ argument ใด และแนะนำวิธีแก้
- อย่าพึ่ง locale หรือ terminal width ในการให้ข้อมูลสำคัญ
- รักษา backwards compatibility ของชื่อ flag และ output format ถ้าเปลี่ยนต้องมี migration

##### การทดสอบ
ทดสอบ happy path, argument ผิด, ไฟล์หาย, permission denied, stdout/stderr และ exit code แยกกัน; ทดสอบ help และกรณีไม่มี argument ด้วย การทดสอบ CLI ผ่าน subprocess ทำให้มั่นใจว่า ผู้ใช้เห็นพฤติกรรมจริง ไม่ใช่แค่ฟังก์ชันภายใน
#### 17. การจัดการข้อผิดพลาด

ใช้ error type ชัดเจน ให้ context และไม่กลืนข้อผิดพลาดแบบเงียบ

##### หลักการพื้นฐาน
ข้อผิดพลาดควรเป็นส่วนหนึ่งของ interface ไม่ใช่สิ่งที่ถูกกลืนแบบเงียบ ใช้ type ที่แยก "ไม่พบ" "อินพุตผิด" "ล้มเหลวชั่วคราว" และ "ล้มเหลวถาวร" ให้ชัด เพิ่ม context เช่น path, key หรือค่าที่ผิด โดยไม่เปิดเผยข้อมูลลับ และส่งต่อ error ระดับล่างพร้อม wrapped message

##### กลยุทธ์
- ตรวจสอบ input ที่ขอบระบบ และ reject เร็วถ้าข้อมูลผิดรูปแบบ
- ใช้ Result/Option ตามภาษา และไม่ใช้ unwrap ในเส้นทางที่ผู้ใช้ทำให้เกิด error ได้
- retry เฉพาะข้อผิดพลาดชั่วคราว พร้อม backoff และขีดจำกัด; ใช้ circuit breaker เมื่อ dependency ล่ม
- บันทึก log ที่มี correlation id และหลีกเลี่ยง
#### 18. ลำดับงาน Git

ใช้ commit เล็ก ๆ, branch ตามงาน, review diff และหลีกเลี่ยงการเขียนประวัติที่แชร์แล้ว

##### หลักการทำงานเป็นชุดย่อย
commit ขนาดเล็กที่ทำเรื่องเดียวช่วยให้ตรวจย้อนหลังและ revert ได้ง่าย feature branch แยกงานออกจากสายหลักจนกว่าจะผ่าน test และ review ข้อความ commit ควรบอกว่าเปลี่ยนอะไรและทำไม ส่วน diff บอกว่าเปลี่ยนอย่างไร

##### การประสานงานและการแก้ conflict
ก่อนแก้ไฟล์ที่คนอื่นอาจแก้ ให้ตรวจสถานะและแบ่ง ownership ของไฟล์ให้ชัด ดึงการเปลี่ยนแปลงล่าสุดและแก้ conflict ในพื้นที่ของตนเอง อย่า rewrite ประวัติที่แชร์แล้ว เช่น rebase หรือ force-push โดยไม่แจ้งทีม ใช้ merge หรือ rebase ตามนโยบายทีม

##### ทางเลือกเมื่อระบบพัง
ใช้ bisect หา commit ที่ทำให้เกิดปัญหา ใช้ revert สร้าง commit ใหม่ที่ย้อนการเปลี่ยนแปลงเมื่อต้องรักษาประวัติ แยก commit ที่เป็น formatting ออกจาก commit ที่เปลี่ยน logic เพื่อให้ diff ตรวจได้ และบันทึกคำสั่งที่ใช้ตรวจใน pull request
#### 19. Ownership และ Borrowing ใน Rust

Rust จัดการหน่วยความจำด้วย owner เดียว, move semantics และ borrowing

##### กฎความเป็นเจ้าของ
Rust กำหนดให้ค่าหน่วยความจำหนึ่งค่ามีเจ้าของ (owner) หนึ่งราย ณ เวลาหนึ่ง เมื่อ owner ออกนอกขอบเขต ค่าจะถูก drop เมื่อย้ายค่า (move) ความเป็นเจ้าของจะโอนไปยังตัวแปรใหม่ ตัวแปรเดิมใช้ไม่ได้ การคัดลอกแบบ Copy เช่น ตัวเลขทำสำเนาได้ ขณะที่ประเภทที่จัดการ heap เช่น String ต้องใช้ clone เมื่อต้องการสำเนาอิสระ

##### การยืม (borrowing)
การอ้างอิงแบบ &T ให้ยืมแบบอ่านอย่างเดียว หลาย reference พร้อมกันได้ แต่แก้ไขไม่ได้ ขณะที่ &mut T ให้ยืมแบบแก้ไขได้ครั้งละหนึ่งราย และห้ามมี &T อื่นที่ยังใช้งานอยู่พร้อมกัน กฎนี้ช่วยกัน data race และ dangling pointer ตั้งแต่ compile time lifetime บอกว่าข้อมูลอ้างอิงมีชีวิตนานพอหรือไม่

##### ข้อจำกัดและแนวปฏิบัติ
ownership ไม่ได้แปลว่าไม่มีการรั่วไหลของหน่วยความจำในทุกกรณี (เช่น Rc cycle) และอาจต้องใช้ RefCell/Mutex เมื่อต้องการแก้ไขผ่าน shared reference พร้อมตรวจเวลาทำงาน ควรออกแบบ data flow ให้ชัดก่อนใช้ interior mutability และเขียน test เพื่อยืนยัน invariants ที่ borrow checker ไม่รู้
#### 20. การทดสอบซอฟต์แวร์

การทดสอบเป็นข้อกำหนดที่รันได้ ครอบคลุม unit, integration และ regression

##### ระดับการทดสอบ
Unit test ตรวจพฤติกรรมของหน่วยเล็ก เช่น ฟังก์ชันหนึ่งตัว โดยแยก dependency ให้มากพอ Integration test ตรวจการเชื่อมต่อระหว่างโมดูล ไฟล์ หรือฐานข้อมูล End-to-end test เดินตามเส้นทางผู้ใช้จริงผ่านระบบทั้งหมด Regression test ล็อกพฤติกรรมที่เคยแก้บั๊กไว้เพื่อกันการย้อนกลับ

##### วิธีคิดแบบทดสอบ
เริ่มจากข้อกำหนดและตัวอย่างขอบเขต: ค่าปกติ ค่าขอบ ค่าผิดพลาด และลำดับเหตุการณ์ที่อาจชนกัน สำหรับบั๊ก ให้เขียน test ที่ล้มเหลวก่อนแก้ แล้วจึงแก้ให้ผ่าน ใช้ property-based testing ตรวจ invariants กับอินพุตจำนวนมาก และใช้ snapshot test กับผลลัพธ์เชิงโครงสร้างโดยไม่ซ่อนการตรวจความหมาย

##### ข้อจำกัดและความน่าเชื่อถือ
Coverage บอกว่าโค้ดถูกเรียก ไม่ได้พิสูจน์ความถูกต้อง และ test ที่เขียนตาม implementation อาจยืนยันบั๊กเดิม ควรทดสอบกับ oracle อิสระหรือข้อมูลที่รู้คำตอบ หลีกเลี่ยงการผูก test กับรายละเอียดภายในที่ไม่จำเป็น และจับเวลา/flakiness ของ test ที่ไม่เสถียร
#### 21. Event Sourcing และ Event Log

Event sourcing เก็บเหตุการณ์ที่เกิดแบบ append-only แล้วสร้าง state ปัจจุบันจาก event

##### หลักการ event sourcing
แทนที่จะเก็บเฉพาะ state ปัจจุบัน ระบบเก็บลำดับเหตุการณ์ที่เปลี่ยนแปลง (event) แบบ append-only แล้วสร้าง state จาก events ตามลำดับ ข้อดีคือ audit trail ตรวจย้อนหลัง replay และสร้าง projection ใหม่ได้ ข้อเสียคือ schema evolution, ขนาด log, การ query state ปัจจุบัน และความซับซ้อนด้าน consistency

##### องค์ประกอบสำคัญ
- event มี id, timestamp, type, payload และ version
- aggregate ตรวจ invariant ก่อนออก event
- projection/read model สร้างจาก event stream และต้อง rebuild ได้
- snapshot ลดเวลา replay แต่เป็นเพียง cache ไม่ใช่ source of truth
- idempotent consumer ป้องกันการประมวลผลซ้ำ

##### ข้อควรระวัง
event เป็นข้อเท็จจริง historical ไม่ควรแก้ย้อนหลัง หากต้องแก้ให้ออก event ใหม่ที่สื่อการแก้ไข แยก source of truth ระหว่าง event store กับ state ปัจจุบันให้ชัด และทดสอบ replay ว่าได้ state เดียวกัน
#### 22. File Locking กับ Optimistic Concurrency

pessimistic locking บล็อกผู้ใช้รายอื่น ส่วน optimistic concurrency ตรวจ version และ retry เมื่อชนกัน

##### สองแนวทาง
Pessimistic locking ให้ผู้เขียนถือ lock ระหว่างแก้ไขเพื่อกันข้อขัดแย้ง แต่ผู้เขียนคนอื่นต้องรอ และเสี่ยง deadlock/ลืมปล่อย lock Optimistic concurrency ไม่ lock ระหว่างทำงาน แต่ตรวจเวอร์ชัน/etag ก่อน commit; ถ้าข้อมูลเปลี่ยนไป ตั้งแต่อ่าน จะ reject แล้วให้ retry

##### การเลือกใช้
- ข้อขัดแย้งบ่อยและงานสั้น: lock แบบระมัดระวังเหมาะสม
- ข้อขัดแย้งน้อยและงานยาว: optimistic เหมาะกว่าและ scale ได้ดี
- ต้องมี idempotency และ retry policy ชัดเจน
- lock ต้องมีลำดับการจับที่ชัด เลี่ยงการถือ lock ข้ามระบบ

##### การทดสอบและข้อจำกัด
จำลองผู้เขียนพร้อมกัน, lost update และ retry การตรวจเวอร์ชัน ป้องกัน lost update ได้เฉพาะเมื่อทุกฝ่ายเข้าร่วมโปรโตคอล
#### 23. ดัชนีค้นหาแบบ Full-Text (FTS)

FTS ใช้ inverted index และ tokenization เพื่อค้นเอกสารจำนวนมากพร้อมการจัดอันดับ

##### กลไกของ full-text search
Full-text search มองข้อความเป็นคำ (token) แล้วสร้าง inverted index จากคำไปยังเอกสาร/ตำแหน่งที่พบ การค้นหาคือการรวมรายการ posting ของคำใน query แล้วจัดอันดับด้วย TF-IDF/BM25 หรือแบบอื่น โดยทั่วไปแยกขั้น tokenization, normalization, stemmer/stopword (ถ้าใช้) และ ranking

##### ภาษาไทยและข้อจำกัด
ภาษาไทยไม่มีช่องว่างระหว่างคำ การใช้ whitespace tokenizer จึงผิดธรรมชาติ

##### ข้อจำกัดของภาษาไทยและดัชนี
ภาษาไทยไม่มีช่องว่างระหว่างคำ จึงใช้ whitespace tokenizer ไม่ได้ การใช้ character bigram พร้อม coverage threshold เป็นวิธีที่ใช้งานได้จริง แต่กว้างเกินไปได้หากใช้ bigram เดียว ส่วน substring fallback ช่วยกับคำสั้นหรือบางส่วน ดัชนีต้องสด: เมื่อเนื้อหาเปลี่ยนต้องสร้างหรืออัปเดต และต้องลบเอกสารที่ถูกลบออก

##### การประเมินผล
วัด precision และ recall กับ query จริง ไม่ใช่แค่ top-1 ตรวจกรณี tokenization, unicode normalization, ความเสถียรของการจัดอันดับ และพฤติกรรมหลังเพิ่ม/ลบเอกสาร SQLite FTS5 ให้ดัชนีฝังตัว แต่แอปยังต้องเลือกนโยบาย tokenization และ ranking เอง หัวข้อที่เกี่ยวข้อง: BM25, SQL
#### 24. SQL และการสืบค้นเชิงสัมพันธ์

SQL เป็นภาษาประกาศสำหรับตารางเชิงสัมพันธ์ ใช้ SELECT filter join aggregate และ transaction

##### รากฐานเชิงสัมพันธ์
SQL ทำงานบนตาราง (relation) ที่มีแถวและคอลัมน์มีชนิดข้อมูล schema ประกาศคีย์และ constraint คำสั่งค้นหาเป็น declarative: บอกผลลัพธ์ที่ต้องการ แล้วฐานข้อมูลเลือก execution plan เอง clause หลักคือ SELECT, WHERE, JOIN, GROUP BY/HAVING และ ORDER BY

##### สิ่งที่ต้องเข้าใจจริง
- NULL ไม่เท่ากับค่าใด ๆ และทำให้ logic เป็นสามค่า (three-valued)
- การ JOIN หลายตารางอาจเพิ่มจำนวนแถว (multiplicity) ก่อน aggregate
- primary key, unique และ foreign key รักษาความถูกต้อง; transaction ให้ atomicity, consistency, isolation, durability
- index ช่วยอ่านเร็วขึ้นแต่เพิ่มต้นทุนการเขียนและพื้นที่
- SQL dialect ต่างกันในรายละเอียด จึงไม่ควรสมมติว่าทุกฐานข้อมูลเหมือนกัน

##### วิธีใช้อย่างปลอดภัย
ใช้ parameterized query เพื่อกัน SQL injection ระบุชื่อ column ที่ต้องการแทน SELECT * ตรวจแผน query เมื่อข้อมูลใหญ่ และเขียน migration ที่ย้อนกลับได้ ระวังการเปลี่ยน schema ที่ทำให้ข้อมูลเดิมเสีย และทดสอบกรณีขอบเขต เช่น NULL และแถวซ้ำ
#### 25. เวลาและ UTC Offset

ทุกคำสั่งใช้ fixed UTC offset ผ่าน --tz หรือ offset ที่ต่อท้าย --at ยังไม่มีฐานข้อมูล timezone/DST ภายใน

เช่น +07:00, -05:30 หรือ Z ถ้าเหตุการณ์อยู่ในประเทศที่มี DST ต้องระบุ offset ที่ถูกต้อง ณ เวลานั้นเอง การคำนวณไม่ได้รวม ΔT และ nutation เต็มรูปแบบ และ BaZi เปลี่ยนวันที่เที่ยงคืนเป็นค่าเริ่มต้น เว้นแต่เปิด --zi-next-day

### 4. การอภิปรายและข้อถกเถียง

ความซับซ้อนเชิง asymptotic และหลักการออกแบบมีประโยชน์ แต่ประสิทธิภาพจริงขึ้นกับค่าคงที่ cache I/O และข้อมูลนำเข้า ระบบที่ดีจึงต้องระบุ invariants ชัดเจน ทดสอบขอบเขต และบันทึกการตัดสินใจด้านสถาปัตยกรรม

### 5. การนำไปใช้

ใช้ในงานออกแบบซอฟต์แวร์ ฐานข้อมูล ระบบค้นหา ระบบ event และ AI operations รวมถึงการทบทวนโค้ด การทดสอบ และการจัดการความล้มเหลว

### 6. ข้อจำกัด ความไม่แน่นอน และคำถามที่ยังเปิดอยู่

ข้อจำกัดคือ benchmark ไม่ทนต่อทุกสภาพแวดล้อม ทฤษฎีความซับซ้อนไม่ครอบคลุมต้นทุนทางวิศวกรรม และระบบจริงมีความไม่แน่นอนจากคนและโครงสร้างพื้นฐาน

### 7. สรุป

เอกสารนี้สังเคราะห์ทฤษฎีและหลักการด้านอัลกอริทึม โครงสร้างข้อมูล ซอฟต์แวร์ ระบบข้อมูล และ AI/ML โดยเน้นการออกแบบที่ตรวจสอบได้ การวัดประสิทธิภาพ และการจัดการความซับซ้อนในระบบจริง เอกสารนี้ควรถูกอ่านเป็นแผนที่ความรู้สำหรับตั้งคำถามและออกแบบการตรวจสอบ ไม่ใช่ชุดคำตอบสุดท้าย

### แหล่งอ้างอิงและที่มา

- curated:realwor-session
- Hastie, Tibshirani & Friedman, The Elements of Statistical Learning (2nd ed., 2009)
- Vaswani et al. (2017), Attention Is All You Need; Jurafsky & Martin, Speech and Language Processing (3rd ed. draft)
- Mitchell, Machine Learning (1997); Hastie, Tibshirani & Friedman, The Elements of Statistical Learning (2nd ed., 2009)
- Goodfellow, Bengio & Courville, Deep Learning (2016)
- Hastie, Tibshirani & Friedman, The Elements of Statistical Learning; Goodfellow, Bengio & Courville, Deep Learning
- Lewis et al. (2020), Retrieval-Augmented Generation for Knowledge-Intensive NLP Tasks
- Sutton & Barto, Reinforcement Learning: An Introduction (2nd ed., 2018)
- Vaswani et al. (2017), Attention Is All You Need
- Cormen, Leiserson, Rivest & Stein, Introduction to Algorithms (CLRS)
- Raymond, The Art of Unix Programming
- The Rust Programming Language; Google SRE Book
- Chacon & Straub, Pro Git
- Klabnik & Nichols, The Rust Programming Language
- Myers, The Art of Software Testing; Beck, Test-Driven Development: By Example
- Kleppmann, Designing Data-Intensive Applications (2017)
- Manning, Raghavan & Schütze, Introduction to Information Retrieval
- Date, SQL and Relational Theory
- crates/astro/src/time.rs


## Body (EN)

### Abstract

This document synthesizes algorithm theory, data structures, software, data systems and AI/ML, emphasizing verifiable design, measured performance and managing complexity in real systems.

### 1. Research questions and scope

- Computing Domain Overview
- Model Evaluation
- Large Language Model
- Machine Learning
- Neural Network
- Overfitting and Underfitting
- Retrieval-Augmented Generation
- Reinforcement Learning
- Supervised Learning
- Transformer
- Unsupervised Learning
- Algorithm
- Big-O Notation
- Data Structures
- Recursion
- CLI Design
- Error Handling
- Git Workflow
- Rust Ownership and Borrowing
- Software Testing
- Event Sourcing and Event Logs
- File Locking vs Optimistic Concurrency
- Full-Text Search Indexing
- SQL and Relational Queries
- Time and UTC Offsets

- Which algorithms and data structures fit a real workload?
- How can software correctness be proved and tested?
- How should data systems preserve consistency and auditability?
- What limits do search indexes and data models have?

### 2. Method and epistemic status

This synthesis separates formal claims (complexity, correctness) from empirical claims (benchmarks, incidents, behavior), using tests, profiling and assumption analysis as checks.

This document has epistemic status `empirical` and consolidates 25 topics from underlying notes, each with its own source in the references list.

### 3. Synthesis by topic

#### 1. Computing Domain Overview

Knowledge of algorithms, data, software, systems and AI/ML as computing disciplines.

##### Scope of computing
Computing covers algorithm theory, data structures, programming languages, operating systems, databases, networks and AI/ML. Some claims are formal (complexity, correctness proofs) and some are empirical (measured performance, real system behavior, software design), so the kind of claim must be explicit.

##### Research and engineering practice
Start from requirements and invariants, then choose data structures and algorithms for the actual workload. Measure with benchmarks and profiling instead of guessing. Verify with tests, property tests and targeted formal reasoning. Data systems need explicit decisions about consistency, concurrency, recovery and audit logs.

##### Limits
Asymptotic complexity does not predict every real workload: constants, cache behavior and I/O matter. Benchmarks can fail to generalize when the environment changes. Engineering claims should state assumptions and evidence. Related topics include algorithms, Big-O, data structures, SQL, FTS indexing, event sourcing and concurrency control.
#### 2. Model Evaluation

Metrics and test procedures for judging how well a model performs on unseen data.

Classification uses accuracy, precision, recall, F1, a confusion matrix and ROC-AUC; regression uses MAE, MSE and RMSE. Keep train, validation and test sets separate, use cross-validation when data is scarce, compare against a baseline and watch for benchmark contamination. LLM evaluation also considers safety and answer quality.
#### 3. Large Language Model

A large text model trained to predict the next token, then aligned to follow instructions and hold conversations.

Typically pretrained on huge amounts of text, then instruction-tuned or RLHF-aligned into an assistant. The model generates text token by token from a prompt, within a context window. Output can be fluent yet wrong (hallucination), so facts should be verified or retrieved, and the model should not be assumed to understand like a human.
#### 4. Machine Learning

A branch of AI in which systems learn patterns from data instead of following hand-written rules.

Key parts: data, features, labels, a model, a loss function, training and generalisation to unseen data. Main settings are supervised, unsupervised and reinforcement learning. Evaluation uses validation and test data that were not seen during training.
#### 5. Neural Network

A layered model that learns weights from data and adjusts them by gradient descent.

A network has input, hidden and output layers. Each node computes a weighted sum of inputs plus a bias and passes it through an activation such as ReLU, sigmoid, tanh or softmax. Training uses a loss and backpropagation to compute gradients, then updates weights with gradient descent. Many layers make it deep learning.
#### 6. Overfitting and Underfitting

Overfitting means memorising training noise and doing poorly on new data; underfitting means a model too simple to capture the pattern.

Overfitting shows a large gap between training and validation performance. Remedies include more data, regularisation (L1/L2), dropout, early stopping and data augmentation. Underfitting has poor performance on both training and validation and needs more capacity or better features. This is the bias–variance trade-off.
#### 7. Retrieval-Augmented Generation

A technique that retrieves relevant documents before an LLM answers, reducing guessing and enabling citations.

Pipeline: split documents into chunks, embed them, store vectors in an index, embed the user query, retrieve the top chunks (optionally rerank), then place them in the prompt so the model grounds its answer and cites sources. Retrieval reduces hallucination but does not remove it, and poor chunking or retrieval causes wrong answers. This crate is a simple keyword-search knowledge base rather than a vector store.
#### 8. Reinforcement Learning

An agent learns actions by interacting with an environment, receiving rewards and adjusting its policy for long-term return.

An agent selects actions in an environment that returns states and rewards; the goal is a policy maximising expected total return. Important ideas: exploration versus exploitation, value functions, Q-learning and policy gradients. Used in games, control and robotics.
#### 9. Supervised Learning

Learning from labelled examples to classify or predict a continuous value.

Classification predicts a discrete label (for example spam or not spam, image classes); regression predicts a continuous number (price, temperature). Training minimises a loss between predictions and labels, and performance is checked on unseen test data. Examples: email filtering, image classification, price prediction.
#### 10. Transformer

An architecture built around self-attention, now the basis of modern language models and LLMs.

Introduced in 2017 (Attention Is All You Need), the transformer replaces recurrent layers with multi-head self-attention, which weighs how relevant every token is to every other token. Positional encodings provide order, and each block has residual connections, layer normalisation and a feed-forward network, allowing efficient parallel training. It enabled BERT and GPT.
#### 11. Unsupervised Learning

Finding structure in data without labels, such as clustering and dimensionality reduction.

There are no labels to compare against. Common tasks are clustering (k-means, hierarchical clustering) to group similar points, dimensionality reduction such as PCA or t-SNE to compress and visualise data, and anomaly detection. Evaluation is harder than supervised learning because no unique correct answer exists.
#### 12. Algorithm

A finite, well-defined sequence of steps that solves a problem, requiring correctness and efficiency.

Key properties are correctness, termination and efficiency. Algorithms can be written as pseudocode or code and are usually designed together with data structures. The word comes from al-Khwarizmi. Classic examples: binary search, merge sort and Dijkstra.
#### 13. Big-O Notation

Asymptotic notation describing how time and memory grow as the input size increases.

O(f(n)) bounds growth while ignoring constants and lower-order terms. Examples: O(1) constant, O(log n) binary search, O(n) one pass, O(n log n) merge sort, O(n²) nested loops, O(2ⁿ) brute-force subsets, O(n!) permutations. Analyse worst, average and best cases; space complexity measures extra memory.
#### 14. Data Structures

Ways of organising data for efficient access, insertion, deletion and lookup.

Examples: arrays (O(1) index access), dynamic arrays, linked lists, stacks (LIFO), queues (FIFO), hash tables (average O(1) lookup), trees (binary search tree, heap, B-tree), graphs and tries. The choice depends on access patterns, ordering needs and memory limits.
#### 15. Recursion

A function that calls itself on smaller subproblems until a base case is reached.

Without a base case the call stack overflows. Each call adds a frame to the call stack. Examples: factorial, Fibonacci, tree traversal and divide and conquer. Memoisation avoids repeated work, and any recursion can be rewritten iteratively.
#### 16. CLI Design

Good CLIs have clear help, meaningful exit codes, data on stdout and diagnostics on stderr.

##### Contract with users
A good CLI has predictable interfaces: consistent command and flag names, `--help` with usage and examples, exit code 0 on success and non-zero on failure, data on stdout and diagnostics on stderr, and explicit handling of `--`/special values.

##### Design rules
- Make commands composable: read stdin/files and emit text or JSON.
- Default to safe behavior; destructive commands need `--dry-run` or a clear scope.
- Errors should name the offending argument and suggest a fix.
- Do not rely on locale or terminal width for essential information.
- Preserve flag and output compatibility; document migrations when changing them.

##### Testing
Test happy paths, invalid arguments, missing files, permission failures, stdout/stderr separation and exit codes. Test `--help` and the no-argument case. Subprocess tests verify what users see, not only internal functions. Related topics: error handling, git workflow.
#### 17. Error Handling

Use explicit error types, add context and never silently swallow failures.

##### Basic principle
Errors are part of the interface, not something to swallow silently. Distinguish not-found, invalid input, temporary failure and permanent failure. Add context such as path, key or offending value without leaking secrets, and propagate lower-level errors with a wrapped message.

##### Strategies
- Validate at system boundaries and reject malformed input early.
- Use Result/Option idioms; avoid unwrap on paths users can trigger.
- Retry only transient failures with backoff and a cap; use a circuit breaker for failing dependencies.
- Log with a correlation id and avoid duplicate logging at every layer.

##### Reliability and honesty
A failed check must be reported as failed, not turned into success. Partial writes and retries need idempotency. In distributed systems, distinguish "not known" from "not found". Tests should cover error paths as carefully as success paths. Related topics: testing, CLI design, systems reliability.
#### 18. Git Workflow

Use small commits, task branches, diff review and avoid rewriting shared history.

##### Small, reviewable steps
Small commits that do one thing make review and bisecting easier. A feature branch isolates work until it passes tests and review. Commit messages should say what changed and why; the diff shows how.

##### Coordination and conflicts
Before editing a file others may touch, check status and make file ownership explicit. Pull recent changes and resolve conflicts locally. Do not rewrite shared history (rebase/force-push) without warning collaborators. Follow the team's merge or rebase policy and rerun tests after integration.

##### Recovery
Use bisect to find a breaking commit and revert to undo safely while preserving history. Separate formatting-only commits from logic changes so the diff stays reviewable, and record verification commands in the pull request.
#### 19. Rust Ownership and Borrowing

Rust manages memory with single ownership, move semantics and borrowing.

##### Ownership rules
Rust gives each value a single owner at a time. When the owner leaves scope, the value is dropped. Moving transfers ownership and makes the old binding unusable; Copy types such as integers are duplicated. Heap types such as String need clone for an independent copy.

##### Borrowing
A shared reference &T allows read-only borrowing and can be aliased; a mutable reference &mut T is exclusive and cannot coexist with active shared references. These rules prevent data races and dangling pointers at compile time. Lifetimes express how long references remain valid.

##### Limits and practice
Ownership does not prevent every leak (for example an Rc cycle), and interior mutability such as RefCell or Mutex shifts some checks to runtime. Design data flow first, use interior mutability only when needed, and test invariants that the borrow checker cannot express. Related topics: error handling, testing.
#### 20. Software Testing

Tests are executable specifications covering unit, integration and regression behavior.

##### Levels of testing
Unit tests check the behaviour of a small unit such as a function, isolating dependencies where practical. Integration tests check how modules, files or databases work together. End-to-end tests exercise a real user flow through the whole system. Regression tests lock in previously fixed behaviour.

##### A testing mindset
Start from requirements and boundaries: normal cases, edge cases, error cases and event orderings that can collide. For a bug, write a failing test before fixing it, then make it pass. Property-based testing checks invariants across many generated inputs; snapshot tests are useful for structured output but should not hide semantic checks.

##### Limits and reliability
Coverage shows that code ran, not that behaviour is correct. Tests written from the implementation may lock in the same bug. Use independent oracles or known-answer data, avoid coupling tests to irrelevant internals, and handle timing or flaky tests explicitly.
#### 21. Event Sourcing and Event Logs

Event sourcing stores immutable events append-only and derives current state from them.

##### Event sourcing principle
Instead of storing only current state, the system stores an append-only sequence of state-changing events and rebuilds state by replaying them. Benefits include an audit trail, replay and rebuilding projections. Costs include schema evolution, log size, querying current state and consistency complexity.

##### Key parts
- Events have id, timestamp, type, payload and version.
- An aggregate checks invariants before emitting an event.
- Projections/read models are built from event streams and must be rebuildable.
- Snapshots reduce replay time but are caches, not the source of truth.
- Idempotent consumers prevent double processing.

##### Cautions
Events are historical facts and should not be edited; corrections should emit new events. Keep clear which store is authoritative for current state, and test that replay produces the same state. Related topics: audit logs, SQL, concurrency.
#### 22. File Locking vs Optimistic Concurrency

Pessimistic locking blocks other writers; optimistic concurrency checks a version and retries on conflict.

##### Two approaches
Pessimistic locking holds a lock while editing to prevent conflicts; other writers wait and must avoid deadlock or forgotten release. Optimistic concurrency avoids holding a lock and checks a version/ETag at commit time; if the data changed since read, the write is rejected and retried.

##### Choosing
- Frequent conflicts and short work favor careful locking.
- Rare conflicts and long work favor optimistic checks and scale better.
- Use idempotency and an explicit retry policy.
- Define lock ordering, avoid holding locks across network calls, and ensure locks are released on every error path.

##### Testing and limits
Simulate concurrent writers, lost updates and retries. A version check prevents lost updates only if every writer participates; direct file edits outside the protocol bypass it. Distributed locks need lease expiry and fencing tokens. Related topics: event sourcing, error handling.
#### 23. Full-Text Search Indexing

Full-text search uses inverted indexes and tokenization to retrieve and rank large document sets.

##### How full-text search works
Full-text search tokenizes text into terms and builds an inverted index mapping each term to documents and positions. A query combines posting lists and ranks matches with TF-IDF/BM25 or another model. Typical stages are tokenization, normalization, optional stemming/stopwords and ranking.

##### Thai and limitations
Thai has no spaces between words, so whitespace tokenization fails. Character bigrams with a coverage threshold are a practical language-independent approach, though they can match too broadly. Substring fallback helps single characters and partial terms. Index freshness matters: if content changes, the index must be rebuilt or updated, and deleted documents must be removed.

##### Evaluation
Measure precision and recall on real queries, not only top-1 accuracy. Check tokenization edge cases, unicode normalization, ranking stability and behavior after adding/deleting documents. SQLite FTS5 provides an embedded index; the application still chooses tokenization and ranking policy. Related topics: BM25, SQL.
#### 24. SQL and Relational Queries

SQL is a declarative language for relational tables using selection, filtering, joins, aggregation and transactions.

##### Relational foundations
SQL operates on relations (tables) with rows and typed columns. A schema declares attributes, keys and constraints. Queries are declarative: state the result you want, and the database chooses an execution plan. Core clauses are SELECT, WHERE, JOIN, GROUP BY/HAVING and ORDER BY.

##### Things to understand
- NULL is not equal to any value and introduces three-valued logic.
- Joining tables can multiply rows before aggregation.
- Primary keys, unique and foreign-key constraints protect integrity; transactions provide atomicity, consistency, isolation and durability.
- Indexes speed reads but cost writes and storage.
- SQL dialects differ; do not assume every database behaves the same.

##### Safe use
Use parameterized queries against SQL injection, name columns instead of SELECT *, inspect query plans for large data, and write reversible migrations. Watch schema changes that break existing data and test NULL and duplicate-row edge cases.
#### 25. Time and UTC Offsets

Every command takes a fixed UTC offset via --tz or an ISO offset on --at; there is no built-in timezone/DST database.

Examples: +07:00, -05:30, Z. For locations with DST, supply the offset in effect at that moment. Calculations do not include full ΔT or nutation. The BaZi day changes at midnight unless --zi-next-day is enabled.

### 4. Discussion and debates

Asymptotic complexity and design principles help, but real performance depends on constants, cache, I/O and input data. Good systems state invariants, test boundaries and record architecture decisions.

### 5. Applications

Use it in software, database, search, event-system and AI-operations work, including code review, testing and failure management.

### 6. Limits, uncertainty and open questions

Benchmarks do not generalize to every environment, complexity theory does not capture engineering cost, and real systems have human and infrastructure uncertainty.

### 7. Conclusion

This document synthesizes algorithm theory, data structures, software, data systems and AI/ML, emphasizing verifiable design, measured performance and managing complexity in real systems. This document should be read as a knowledge map for asking questions and designing checks, not as a final set of answers.

### References and sources

- curated:realwor-session
- Hastie, Tibshirani & Friedman, The Elements of Statistical Learning (2nd ed., 2009)
- Vaswani et al. (2017), Attention Is All You Need; Jurafsky & Martin, Speech and Language Processing (3rd ed. draft)
- Mitchell, Machine Learning (1997); Hastie, Tibshirani & Friedman, The Elements of Statistical Learning (2nd ed., 2009)
- Goodfellow, Bengio & Courville, Deep Learning (2016)
- Hastie, Tibshirani & Friedman, The Elements of Statistical Learning; Goodfellow, Bengio & Courville, Deep Learning
- Lewis et al. (2020), Retrieval-Augmented Generation for Knowledge-Intensive NLP Tasks
- Sutton & Barto, Reinforcement Learning: An Introduction (2nd ed., 2018)
- Vaswani et al. (2017), Attention Is All You Need
- Cormen, Leiserson, Rivest & Stein, Introduction to Algorithms (CLRS)
- Raymond, The Art of Unix Programming
- The Rust Programming Language; Google SRE Book
- Chacon & Straub, Pro Git
- Klabnik & Nichols, The Rust Programming Language
- Myers, The Art of Software Testing; Beck, Test-Driven Development: By Example
- Kleppmann, Designing Data-Intensive Applications (2017)
- Manning, Raghavan & Schütze, Introduction to Information Retrieval
- Date, SQL and Relational Theory
- crates/astro/src/time.rs

