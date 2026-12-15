# ผลลัพธ์ดิบจาก `realwor` — 8 สิงหาคม 1992 เวลา 16:49 น. ยะลา

ข้อมูลที่ใช้: เกิด 1992-08-08 16:49 (+07:00), พิกัด 6.5411°N, 101.2804°E
ไฟล์ข้อมูลดิบเป็นข้อความที่ CLI ของ `realwor` พิมพ์ออกมาตรง ๆ;
ไฟล์ `1992-08-08_reading_full.txt` เป็นการตีความที่สร้างจาก rule tables ภายในโปรแกรม
(ไม่ใช่ AI ภายนอก) และไฟล์ `1992-08-08_quick_full.txt` เป็นเอกสารรายงานที่สร้างจาก
คำสั่งหนึ่งบรรทัด (คำตีความ + ผลคำนวณเต็ม) โดยใช้เวลาปัจจุบันของเครื่องเป็นเวลาอ้างอิง

| ไฟล์ | คำสั่ง |
| --- | --- |
| [`1992-08-08_bazi_full.txt`](1992-08-08_bazi_full.txt) | `realwor bazi --at "1992-08-08 16:49" --tz +07:00 --lon 101.2804E --gender male --annual 2026 --monthly 2026` |
| [`1992-08-08_western_placidus.txt`](1992-08-08_western_placidus.txt) | `realwor western --at "1992-08-08 16:49" --tz +07:00 --lat 6.5411N --lon 101.2804E --houses placidus` |
| [`1992-08-08_western_porphyry.txt`](1992-08-08_western_porphyry.txt) | `realwor western --at "1992-08-08 16:49" --tz +07:00 --lat 6.5411N --lon 101.2804E --houses porphyry` |
| [`1992-08-08_vedic_lahiri_full.txt`](1992-08-08_vedic_lahiri_full.txt) | `realwor vedic --at "1992-08-08 16:49" --tz +07:00 --lat 6.5411N --lon 101.2804E --ayanamsa lahiri --vargas --antar` |
| [`1992-08-08_vedic_kp_full.txt`](1992-08-08_vedic_kp_full.txt) | `realwor vedic --at "1992-08-08 16:49" --tz +07:00 --lat 6.5411N --lon 101.2804E --ayanamsa kp --vargas --antar` |
| [`1992-08-08_vedic_raman_full.txt`](1992-08-08_vedic_raman_full.txt) | `realwor vedic --at "1992-08-08 16:49" --tz +07:00 --lat 6.5411N --lon 101.2804E --ayanamsa raman --vargas --antar` |
| [`1992-08-08_humandesign.txt`](1992-08-08_humandesign.txt) | `realwor humandesign --at "1992-08-08 16:49" --tz +07:00` |
| [`1992-08-08_transits_2026-12-15.txt`](1992-08-08_transits_2026-12-15.txt) | `realwor transits --at "2026-12-15 12:00" --tz +07:00 --natal-at "1992-08-08 16:49" --natal-tz +07:00 --lat 6.5411N --lon 101.2804E` |
| [`1992-08-08_hdtransit_2026-12-15.txt`](1992-08-08_hdtransit_2026-12-15.txt) | `realwor hdtransit --at "1992-08-08 16:49" --tz +07:00 --transit-at "2026-12-15 12:00" --transit-tz +07:00` |
| [`1992-08-08_reading_full.txt`](1992-08-08_reading_full.txt) | `realwor reading --at "1992-08-08 16:49" --tz +07:00 --lat 6.5411N --lon 101.2804E --gender male --now "2026-12-15 12:00 +07:00"` |
| [`1992-08-08_quick_full.txt`](1992-08-08_quick_full.txt) | `realwor 08/08/1992 16.49 Yala ชาย` (อ่านสถานที่จากฐานข้อมูล; ใช้เวลาปัจจุบันเป็นเวลาอ้างอิง) |

## ยังต้องใช้ข้อมูลเพิ่ม

- `synastry`: ต้องมีวันเวลาเกิดและสถานที่ของอีกคน
- `hdcomposite`: ต้องมีวันเวลาเกิดของอีกคน

## หมายเหตุ

ตำแหน่งดาราศาสตร์เป็น low-precision analytical ephemeris; ควรตรวจสอบกับโปรแกรม/ephemeris
มาตรฐานอีกครั้งหากใช้กับเหตุการณ์สำคัญหรือเวลาเกิดใกล้ขอบราศี/ขอบนักษัตร/ขอบ solar term
