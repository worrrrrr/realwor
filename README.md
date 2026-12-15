# Realwor

ระบบโหราศาสตร์และเครื่องคิดเลขคณิตศาสตร์ขั้นสูงที่เขียนด้วย **Rust** โดยไม่ใช้ dependency ภายนอก
ออกแบบเป็น workspace แยก library ออกเป็นสองแกนหลัก คือ `crates/astro` (โหราศาสตร์ 4 แขนง) และ
`crates/calc` (เครื่องคิดเลขแบบ WolframAlpha) พร้อม CLI ชื่อ `realwor` สำหรับใช้งานจริง

> สถานะ: **v0.4.0** — ใช้งานได้ครบทั้ง 4 แขนงและเครื่องคิดเลข พร้อมส่วนขยาย
> (Shodashavarga, Antardasha, Graha Drishti, ayanamsa หลายระบบ, Porphyry, Essential Dignity,
> Transits, Synastry, BaZi annual/monthly/interactions, HD composite/transit)
> และ **rule-based interpretation engine** ที่ตีความได้ทั้งสี่ระบบ + synthesis
> พร้อม **one-line quick report** ที่รวมผลคำนวณเต็มกับคำตีความไว้ในเอกสารเดียว
> มีชุดทดสอบ 163 tests

---

## 1. โครงสร้าง Workspace

| Path | Crate / Library | หน้าที่ |
| --- | --- | --- |
| [`crates/astro`](crates/astro) | `realwor-astro` / `astro` | เวลาดาราศาสตร์ (JD), ephemeris, BaZi, Vedic, Western, Human Design |
| [`crates/calc`](crates/calc) | `realwor-calc` / `calc` | parser, exact arithmetic, symbolic math, solver, units, number theory, natural language |
| [`crates/cli`](crates/cli) | `realwor` (binary) | คำสั่ง `calc`, `bazi`, `western`, `transits`, `synastry`, `vedic`, `humandesign`, `hdcomposite`, `hdtransit`, `reading`, `quick`, `places`, REPL และ help |

ใช้ Rust edition 2021 ไม่มี dependency จาก crates.io ทั้งหมดเขียนเองเพื่อให้ build ได้แบบ offline
และคุมความแม่นยำ/ขอบเขตของแต่ละเอนจินได้ชัดเจน

---

## 2. เริ่มต้นใช้งาน

ต้องมี Rust toolchain (พัฒนาและทดสอบด้วย `rustc 1.100.1`)

```bash
cargo build --release
cargo test --workspace
```

ตัว executable จะอยู่ที่ `target/release/realwor` (`realwor.exe` บน Windows)
ระหว่างพัฒนาสามารถใช้ `cargo run -p realwor -- <คำสั่ง>`

### ตัวอย่างเร็ว

```bash
# เครื่องคิดเลข
realwor calc "1/3 + 1/4"
realwor calc "solve x^2 - 5x + 6 = 0"
realwor calc "derivative of x^2 * sin(x)"
realwor calc "integrate x^2 from 0 to 1"
realwor calc "convert 10 km to miles"
realwor calc "what is 15% of 250?"

# ไม่ใส่ query = เข้าโหมด REPL
realwor calc

# BaZi
realwor bazi --at "2000-01-01 12:00" --tz +00:00 --gender male
realwor bazi --at "2024-01-01 12:00" --tz +07:00 --lon 100.5E --true-solar-time --gender female

# Western
realwor western --at "1990-05-15 14:30" --tz +07:00 --lat 13.75N --lon 100.5E --houses placidus
realwor western --at "1990-05-15 14:30" --tz +07:00 --lat 13.75N --lon 100.5E --houses porphyry
realwor transits --at "2026-12-15 12:00" --tz +07:00 --natal-at "1990-05-15 14:30" --natal-tz +07:00 --lat 13.75N --lon 100.5E
realwor synastry --at "1990-05-15 14:30" --tz +07:00 --lat 13.75N --lon 100.5E --other-at "1992-08-08 16:49" --other-tz +07:00 --other-lat 6.5411N --other-lon 101.2804E

# Vedic
realwor vedic --at "2024-01-01 12:00" --tz +05:30 --lat 28.6139N --lon 77.209E
realwor vedic --at "2024-01-01 12:00" --tz +05:30 --lat 28.6139N --lon 77.209E --ayanamsa kp --vargas --antar

# Human Design
realwor humandesign --at "1990-05-15 14:30" --tz +07:00
realwor hdcomposite --at "1990-05-15 14:30" --tz +07:00 --other-at "1992-08-08 16:49" --other-tz +07:00
realwor hdtransit --at "1992-08-08 16:49" --tz +07:00 --transit-at "2026-12-15 12:00" --transit-tz +07:00

# BaZi: interactions, annual pillars and monthly pillars
realwor bazi --at "1992-08-08 16:49" --tz +07:00 --lon 101.2804E --gender male --annual 2026 --monthly 2026

# Rule-based interpretation appended to any chart command
realwor western --at "1992-08-08 16:49" --tz +07:00 --lat 6.5411N --lon 101.2804E --interpret
realwor vedic --at "1992-08-08 16:49" --tz +07:00 --lat 6.5411N --lon 101.2804E --interpret --now "2026-12-15 12:00 +07:00"

# Full interpretation across all four systems + synthesis
realwor reading --at "1992-08-08 16:49" --tz +07:00 --lat 6.5411N --lon 101.2804E --gender male --now "2026-12-15 12:00 +07:00"

# One-line quick report (date, time, place, gender) — reads like a document
realwor 08/08/1992 16.49 Yala ชาย
realwor 08/08/1992 16:49 "Chiang Mai" หญิง
realwor places    # list built-in places

# ดูตัวเลือกทั้งหมด
realwor --help
realwor bazi --help
realwor calc --help
```

**เวลาทุกคำสั่ง:** ใช้ fixed UTC offset ผ่าน `--tz` (หรือใส่ offset ต่อท้าย `--at` แบบ ISO 8601)
ยังไม่มี timezone/DST database ภายใน จึงไม่ปรับ daylight saving ให้อัตโนมัติ
latitude/longitude ใช้ทศนิยมองศา ละติจูดเหนือเป็นบวก ลองจิจูดตะวันออกเป็นบวก และรับ suffix
`N/S/E/W` ได้ เช่น `13.75N`, `100.5E`
โหมด `realwor 08/08/1992 16.49 Yala ชาย` จะค้นหาสถานที่จากฐานข้อมูลในตัว (77 จังหวัดของไทย
และเมืองหลักที่ไม่มี DST) และใช้ค่าพิกัด approximate; ถ้าต้องการพิกัด/timezone ที่แน่นอนหรืออยู่นอกฐานข้อมูล
ให้ใช้คำสั่งเต็มพร้อม `--lat`, `--lon`, `--tz`

### ตัวอย่างผลลัพธ์

```text
$ realwor calc "solve x^2 - 5x + 6 = 0"
Equation solutions: solve x^2 - 5x + 6 = 0 for x
= x = 2
= x = 3

Steps:
  1. Start from x^2 - 5x + 6 = 0 and move every term to one side.
  2. Rewrite the equation as x^2 - 5x + 6 = 0 and read off the polynomial in x.
  3. Polynomial degree: 2.
  4. Rational Root Theorem candidates that work: 2, 3.
```

```text
$ realwor bazi --at "2000-01-01 12:00" --tz +00:00 --gender male
BaZi — Four Pillars
Time          : 2000-01-01 12:00:00 (Saturday) +00:00
Day master    : 戊 Wu (Yang, Earth)

Pillars
  Year  : 己卯 (Ji Mao)    | stem 劫財 (Rob Wealth)        | hidden 乙 (Direct Officer)
  Month : 丙子 (Bing Zi)   | stem 偏印 (Indirect Resource) | hidden 癸 (Direct Wealth)
  Day   : 戊午 (Wu Wu)     | stem 比肩 (Friend)            | hidden 丁 (Direct Resource), 己 (Rob Wealth)
  Hour  : 戊午 (Wu Wu)     | stem 比肩 (Friend)            | hidden 丁 (Direct Resource), 己 (Rob Wealth)
...
```

```text
$ realwor humandesign --at "1990-05-15 14:30" --tz +07:00
Human Design Chart
Birth      : 1990-05-15 14:30:00 (Tuesday) +07:00
Design     : 1990-02-15 11:12:48.812 (Thursday) +07:00 (Sun 88° of solar arc before birth)
Type       : Projector
Authority  : Emotional (Solar Plexus) — ...
Profile    : 6/2
Definition : Split definition
Cross      : Left Angle Cross (gates 23/43 | 30/29)
...
```

---

## 3. รายละเอียดเอนจิน

### 3.1 `astro::bazi` — BaZi / Four Pillars (八字)

- ปีและเดือนของ BaZi เปลี่ยนที่ขอบ **solar terms** ไม่ใช่ขอบปีปฏิทิน:
  ปีใหม่เริ่มที่ **Li Chun (315° apparent solar longitude)** และเดือนเปลี่ยนทุก 30° ของลองจิจูดสุริยะ
- เสา 4 ต้น (Year / Month / Day / Hour) พร้อมชื่อจีน-พินอิน
- Day pillar ใช้จุดอ้างอิง **2000-01-01 = 戊午 (Wu Wu)** และสูตร `(JDN + 49) mod 60`
  (ตรวจสอบกับปฏิทินจีนหลายแหล่งแล้ว)
- Hour pillar ตามกฎ **Five Rats** (Zi hour stem ขึ้นกับ day stem)
- **Ten Gods (十神)** ของ stem ทั้ง 4 และของ hidden stems ในทุก branch
- Hidden stems (藏干) ครบตามตำรา, นับธาตุทั้งแบบ 8 ตัวอักษรที่มองเห็นและแบบ hidden stems
- **Luck cycles (大运)**: กำหนดทิศทางตาม polarity ของปีเกิด + เพศ, อายุเริ่มต้น = จำนวนวันถึง
  solar-term boundary ถัดไป/ก่อนหน้า ÷ 3, สร้าง 8 รอบ รอบละ 10 ปี
- ตัวเลือก `--true-solar-time`: แก้เวลาเกิดด้วย longitude correction + **equation of time**
  ก่อนคำนวณ day/hour pillar (year/month ยังคงอิงเวลาจริงของเหตุการณ์)
- ตัวเลือก `--zi-next-day`: มอง 23:00–23:59 เป็นต้นวันถัดไป (late Zi hour)
- แสดงธาตุ principal ของ branch, hidden element counts, element ratios และ animal ของปี
- **Interactions (合冲害破会)**: stem combinations (甲己, 乙庚, 丙辛, 丁壬, 戊癸),
  stem clashes (甲庚, 乙辛, 丙壬, 丁癸 — 戊/己 ไม่มี clash), branch clashes (六冲),
  six harmonies (六合), three harmonies (三合 → element), directional meetings (三会 → element),
  harms (六害) และ destructions (六破) — ตรวจได้ทั้งในดวงเกิดและกับเสาปีจร
- **Annual pillars (流年)**: `--annual 2026` / `2024-2028` / `2024,2026`
  แสดงเสาปีจร, Ten God ของ stem ปีจร และ interactions กับเสาเกิด
- **Monthly pillars**: `--monthly <Li Chun year>` แสดง 12 เสาเดือน (Yin → Chou)

### 3.2 `astro::western` — Western Tropical Astrology

- ดาวเคราะห์ 10 ดวง (Sun ถึง Pluto) + **Mean North Node**
- ตำแหน่งองศาในราศี, house 1–12, speed องศา/วัน และสถานะ retrograde
- **Ascendant / Midheaven** คำนวณจาก local sidereal time + obliquity + latitude
- ระบบเรือน: **Placidus**, **Porphyry**, **Equal**, **Whole-sign**
  - Placidus ใช้ iteration ของ semi-arc ตามแบบแผน ถ้า latitude สูงจนคอร์ดไม่สมบูรณ์จะคืน error
    พร้อมแนะนำให้ใช้ Equal/Whole-sign (บริเวณขั้วโลก)
  - Porphyry แบ่ง quadrant ระหว่าง Asc–IC–Dsc–MC เป็นสามส่วนเท่า ๆ กัน ใช้ได้แม้ละติจูดสูง
  - Whole-sign: cusp ของเรือน 1 = 0° ของราศีที่ Ascendant ตกอยู่ แต่ `ascendant` ในโครงสร้าง
    ยังคงเป็นองศา Ascendant จริง
- **Aspects**: Conjunction, Sextile, Square, Trine, Opposition, Quincunx พร้อม orb
  (conj/opp 8°, square/trine 8°, sextile 6°, quincunx 3°)
- Moon phase (8 เฟส), elongation, illumination
- สมดุลธาตุ (Fire/Earth/Air/Water) และ modality (Cardinal/Fixed/Mutable) ของดาว 10 ดวง
- **Essential dignity**: domicile (+5), exaltation (+4), detriment (−5), fall (−4),
  peregrine (0) — ใช้ rulers แบบดั้งเดิมสำหรับ 7 ดาว และ modern rulers สำหรับ Uranus/Neptune/Pluto
- **Transits** (`astro::transit`): ตำแหน่งดาวจร geocentric + aspects ต่อดาวเกิด, Mean Node
  และ Angles ทั้งสี่ (Asc, MC, Dsc, IC) พร้อม orb/applying–separating (orbs:
  conjunction/opposition 3°, square/trine 2.5°, sextile 2°, quincunx 1°)
- **Synastry**: cross-aspects จากดาวของดวง A ไปยังดาวของดวง B (direction คงไว้) เรียงตาม orb
  โดยใช้ orb แบบ natal chart

### 3.3 `astro::vedic` — Vedic / Jyotish

- **Ayanamsa หลายระบบ**: Lahiri (Chitrapaksha, linear fit จากตารางรายปีของ Vedara:
  23.857073° ที่ 2000-01-01 00:00 UTC, precession 50.288″/ปี), Krishnamurti (KP) และ Raman
  (KP/Raman ใช้ fixed offset จาก Lahiri โดย anchor กับค่าตารางปี 2000 และ 2025)
- 9 grahas: Sun, Moon, Mars, Mercury, Jupiter, Venus, Saturn, **Rahu, Ketu**
  (ใช้ **mean lunar node**; Ketu = Rahu + 180°)
- ตำแหน่ง sidereal, rashi (D1), องศาในราศี, **nakshatra + pada (1–4)**, **navamsa (D9)**
- **Shodashavarga**: D1, D2, D3, D4, D7, D9, D10, D11 (Rudramsa), D12, D16, D20, D24,
  D27, D30, D40, D45, D60 — คำนวณราศีใน varga และองศาภายใน varga ตามกฎ Parashari
  (รวม D30 แบบแบ่งไม่เท่า และ D11 แบบนับถอยหลังจากราศี)
- **Graha Drishti**: ทุก graha มองเรือน 7; Mars เพิ่ม 4/8; Jupiter เพิ่ม 5/9; Saturn เพิ่ม 3/10;
  Rahu/Ketu ในระบบนี้มองเฉพาะ 7 (some schools add 5/9)
- **Whole-sign houses** นับจาก Lagna
- **Panchang**: Tithi (Shukla/Krishna 1–15), Vaara (วันตามปฏิทินท้องถิ่น), Nitya Yoga, Karana
- **Vimshottari Dasha**: birth lord, balance at birth, mahadasha 9 ช่วง พร้อมวันเริ่ม/สิ้นสุด
  และ **antardasha 9 ช่วงในทุก mahadasha** (สัดส่วน years ของ lord × mahadasha years / 120;
  สำหรับ mahadasha แรก antardasha คิดจาก conceptual start จึงอาจมีบางช่วงก่อนวันเกิด)
  ใช้ปี 365.2425 วัน
- Lagna พร้อม nakshatra/pada/navamsa

### 3.4 `astro::human_design` — Human Design

- **Personality (conscious)** ณ เวลาเกิด และ **Design (unconscious)** ณ ขณะที่ดวงอาทิตย์อยู่ก่อนหน้า
  **88° ของ solar arc** (หา Design JD ด้วย Newton iteration)
- 13 activation points: Sun, Earth, Moon, North Node, South Node, Mercury, Venus, Mars,
  Jupiter, Saturn, Uranus, Neptune, Pluto
- แปลงลองจิจูด tropical เป็น **Rave Mandala**:
  - **Gate 41 เริ่มที่ 2° Aquarius (302°)**, แต่ละ gate กว้าง 5°37′30″
  - ลำดับ gate บนวงล้อ: 41, 19, 13, 49, 30, 55, 37, 63, 22, 36, 25, 17, 21, 51, 42, 3, 27, 24,
    2, 23, 8, 20, 16, 35, 45, 12, 15, 52, 39, 53, 62, 56, 31, 33, 7, 4, 29, 59, 40, 64, 47, 6,
    46, 18, 48, 57, 32, 50, 28, 44, 1, 43, 14, 34, 9, 5, 26, 11, 10, 58, 38, 54, 61, 60
  - แต่ละ gate มี line/color/tone/base (6/6/6/5) ตามสัดส่วนภายใน
- **36 channels** และ **9 centers** (Head, Ajna, Throat, G, Heart, Spleen, Solar Plexus, Sacral, Root)
- สรุป **Type** (Manifestor / Generator / Manifesting Generator / Projector / Reflector),
  **Strategy**, **Authority**, **Profile** (line ของ Personality Sun / Design Sun),
  **Definition** (Single / Split / Triple / Quadruple), **Signature / Not-self theme**
- **Incarnation Cross**: gates ของ Personality Sun/Earth และ Design Sun/Earth + geometry
  (Right Angle / Juxtaposition / Left Angle) — ยังไม่ตั้งชื่อ cross ตามตำรา
- **Composite chart**: รวม active gates ของสองดวง → คำนวณ channels, centers, type, authority,
  definition ของ bodygraph รวม (structural composite; ไม่ได้จำแนก electromagnetic/companionship)
- **Transit overlay**: เพิ่ม 13 transiting activations เข้ากับ gate set เดิม → new channels,
  centers ที่ถูก define เพิ่ม, combined type/authority/definition
- หมายเหตุ: Human Design variables (PHS, Environment, Motivation, Perspective ฯลฯ) ยังไม่คำนวณ;
  nodes ใช้ mean node

### 3.5 `astro::interpret` — rule-based interpretation

- **ไม่เรียก AI หรือบริการภายนอก**: ข้อความทั้งหมดสร้างจากตารางคำศัพท์และเงื่อนไขคงที่ในโค้ด
  (`crates/astro/src/interpret/`) จึงรันได้ offline และให้ผลซ้ำได้
- ตีความได้ครบ:
  - **BaZi**: Day Master, ค่าความสมดุลแบบ heuristic, ธาตุที่ควรเสริม, Ten Gods, interactions,
    luck cycle ปัจจุบัน (เมื่อระบุ `--now` หรือใช้เวลาปัจจุบัน)
  - **Vedic**: ลัคนา/นักษัตร, ตำแหน่งเกราะห์, เจ้าเรือน 12 เรือน, Panchang, โยคะที่ตรวจพบ,
    มหาทศา/อันตรทศาปัจจุบัน
  - **Western**: Sun–Moon–Asc, ดาวเจ้าดวง, แกนอาชีพ, ดาวรายดวง, essential dignity,
    aspects สำคัญ, สมดุลธาตุ/โหมด
  - **Human Design**: type/strategy/authority/profile/definition, ศูนย์เปิด–ปิด,
    ช่องทาง, ประตู Cross และช่วงอายุของเส้น 6
  - **Synthesis**: รวม theme signals จากทั้งสี่ระบบ และแสดงเฉพาะธีมที่อย่างน้อยสองศาสตร์ชี้ตรงกัน
- ตีความส่วนขยายได้ด้วย: `transits`, `synastry`, `hdcomposite`, `hdtransit` (ใช้ `--interpret`)
- **One-line quick report**: `realwor 08/08/1992 16.49 Yala ชาย` รวมภาคคำตีความ (สรุป +
  ทั้ง 4 ศาสตร์) และภาคผนวกผลคำนวณเต็ม (BaZi, Vedic รวม varga/antardasha, Western, Human Design)
  โดยค้นหาสถานที่จากฐานข้อมูลในตัว; `realwor places` ใช้ดูรายชื่อสถานที่
- **Human Design Incarnation Cross** อ่านแบบง่าย: แสดงความหมายของรหัส `7/13 | 2/1`
  (Personality Sun/Earth | Design Sun/Earth) และความหมายของแต่ละประตูเป็นภาษาไทย
- ข้อจำกัด: เป็นกฎเชิงสัญลักษณ์ ไม่ใช่คำทำนาย; Day Master scoring/โยคะที่ตรวจเป็นชุดกฎแบบง่าย
  ไม่ครบทุกตำรา; ไม่มี AI/personalization; ควรใช้เพื่อการสะท้อนคิด ไม่ใช่การแพทย์/การเงิน/กฎหมาย

### 3.6 `calc` — เครื่องคิดเลขแบบ WolframAlpha

กระบวนการทำงานหลัก: normalize ข้อความ → ตรวจ intent → parse → แก้สมการ/อนุพันธ์/อินทิกรัล/แปลงหน่วย → แสดงคำตอบพร้อมขั้นตอน

**ความสามารถหลัก**

- **Exact arithmetic**: เศษส่วน rational (`i128`) และ decimal ที่ parse เป็นเศษส่วนตรง เช่น `0.1 + 0.2 = 0.3`
  โดยไม่เพี้ยนแบบ binary floating point; ถ้าเกินช่วงจะ fallback เป็น `f64`
- **Parser**: `+ - * / ^`, วงเล็บ, unary minus, implicit multiplication (`2x`, `2(x+1)`, `(x+1)(x+2)`),
  factorial (`5!`), percent (`50%`), วิทยาศาสตร์ `1e3`, ตัวแปร, ฟังก์ชัน
- **ฟังก์ชัน**: `sin cos tan sec csc cot`, inverse/hyperbolic, `sqrt cbrt abs exp ln log log2 log10`,
  `floor ceil round sign`, `min max gcd lcm mod factorial binomial`, `mean median stdev variance sum`,
  `fib rad deg`
- **ค่าคงที่**: `pi`, `tau`, `e`, `phi` (มุมเริ่มต้นเป็น radians)
- **Simplify / Expand**:
  - `simplify`: จัดรูปพหุนามแบบ flat, รวมพจน์, ตัด 0/1, fold ค่าคงที่
  - `expand`: กระจายผลคูณ/ยกกำลังแล้วเก็บพจน์เหมือนกัน (รวมพหุนามหลายตัวแปร)
- **Factor**:
  - จำนวนเต็ม: prime factorization (Miller–Rabin + Pollard's rho รองรับถึง 64-bit)
  - พหุนาม: ดึง rational linear factors ออกมาเป็น `(qx − p)` และคืน factor ที่เหลือ
    (ถ้าเป็นพหุนามดีกรีสูงที่ยังแยกต่อได้ จะคืนก้อนเดิมพร้อมหมายเหตุ)
- **Equation solving** (ตัวแปรเดียว):
  - พหุนาม: Rational Root Theorem + synthetic division, quadratic formula,
    ราก irrational/ซับซ้อน, และ **Durand–Kerner** สำหรับพหุนามดีกรี ≥ 3 ที่ไม่มี rational roots
  - แสดงผล exact / real / complex, multiplicity, identity, no solution
- **Differentiation**: power, product, quotient, chain rules; ฟังก์ชันพื้นฐานทั้งหมด;
  รองรับ `d/dx`, `derivative of ...`, `differentiate ...`, `second derivative of ...`,
  `with respect to t`
- **Integration**:
  - Indefinite: polynomial, power, linear-substitution forms (`sin(ax+b)`, `cos`, `exp`, `ln`,
    `sqrt`, `1/(ax+b)`, `x^n` ฯลฯ)
  - Definite: ใช้ antiderivative เมื่อมี + **adaptive Simpson quadrature** (tolerance 1e-10, depth 24)
  - รองรับ `integrate x^2 from 0 to 1`, `integral of sin(x) dx from 0 to pi`,
    `integral from 0 to 1 of x^2 dx`
- **Unit conversion**: length, mass, time, temperature (affine), area, volume, speed, energy,
  pressure, digital information, angle; alias หลายรูปแบบ เช่น `km`, `kilometers`, `sq ft`,
  `°C`, `km per hour`; รองรับ `convert 10 km to miles`, `10 km in miles`,
  `how many km in 10 miles`
- **Number theory**: primality test, next prime, gcd/lcm, Fibonacci,
  `factor 360`, `is 97 prime?`
- **Statistics**: mean/average, median, variance, standard deviation (population),
  sum — ทั้ง `mean of 1, 2, 3` และ `mean(1, 2, 3)`
- **Percentages**: `15% of 250`, `increase 200 by 15%`, `decrease 200 by 15%`,
  `200 increased by 15%`
- **ขั้นตอน**: `CalcResult` มี `kind`, `interpreted`, `answer`, `steps`, `notes`
  และ `render()` สำหรับแสดงผลแบบข้อความ

**ตัวอย่าง query**

| Query | ผลลัพธ์หลัก |
| --- | --- |
| `1/3 + 1/4` | `7/12` และ `≈ 0.583333333333` |
| `what is 15% of 250?` | `37.5` |
| `solve x^2 + 1 = 0` | `x = i`, `x = -i` |
| `solve x^5 - x - 1 = 0` | รากจริง 1 ราก + complex 4 ราก (numeric) |
| `factor x^2 - 5x + 6` | `(x - 2) * (x - 3)` |
| `factor 360` | `360 = 2^3 × 3^2 × 5` |
| `derivative of x^2 * sin(x)` | `2 * x * sin(x) + x^2 * cos(x)` |
| `integrate x^2 from 0 to 1` | `1/3` และ `≈ 0.333333333333` |
| `convert 10 km to miles` | `10 km = 6.213711922373 mi` |

**ข้อจำกัดของ calc (v0.1)**

- แก้สมการได้เฉพาะสมการพหุนามตัวแปรเดียว (ยังไม่รองรับระบบสมการหรือสมการ trig/log โดยตรง)
- integration มีกฎจำกัด ไม่ได้ทำ symbolic integration แบบ general (u-substitution, by parts,
  partial fractions); definite integral ที่ไม่มีกฎจะใช้ numerical quadrature
- ตัว evaluator เป็นจำนวนจริง (complex เกิดได้เฉพาะรากของสมการพหุนาม)
- ยังไม่มี matrices/vectors, plotting, base conversion, series, limits, ODE
- natural language เป็น pattern-based ตามตัวอย่าง ไม่ใช่ LLM
- หน่วยเป็น US customary สำหรับ gallon/quart/pint/cup/fl oz; ไม่มี currency (ต้องใช้ rate ภายนอก)

---

## 4. Library API

### Astro

```rust
use astro::bazi::{compute_bazi, BaziOptions, Gender};
use astro::human_design::compute_human_design;
use astro::time::Moment;
use astro::vedic::compute_vedic;
use astro::western::{compute_western, HouseSystem};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let moment = Moment::parse("1990-05-15 14:30", 7 * 60)?; // +07:00

    let bazi = compute_bazi(
        moment,
        Some(100.5),
        &BaziOptions {
            gender: Some(Gender::Male),
            use_true_solar_time: false,
            late_zi_next_day: false,
        },
    )?;
    println!("Day master: {}", bazi.day_master.english());

    let western = compute_western(moment, 13.75, 100.5, HouseSystem::Placidus)?;
    println!("Ascendant: {}", astro::western::format_zodiac_longitude(western.ascendant));

    let vedic = compute_vedic(moment, 13.75, 100.5)?;
    println!("Lagna: {}", vedic.lagna_rashi_name());

    let hd = compute_human_design(moment)?;
    println!("{} — {}", hd.hd_type.name(), hd.profile_label());
    Ok(())
}
```

### Calc

```rust
use calc::calculate;

let result = calculate("integrate x^2 from 0 to 1")?;
println!("{}", result.render());
// Definite integral: integral from 0 to 1 of x^2 dx
// = 1/3
// ≈ 0.333333333333
// ...
```

ทุก crate ใช้ `cargo test -p realwor-astro`, `cargo test -p realwor-calc`,
`cargo test -p realwor` หรือ `cargo test --workspace` ได้

---

## 5. ความแม่นยำและข้อจำกัดทางโหราศาสตร์

### Ephemeris ภายใน

- Sun: Meeus apparent geocentric longitude (mean longitude + equation of centre + aberration/nutation term)
- Moon: Schlyter's series + perturbation terms หลัก
- Planets: JPL approximate Keplerian elements (1800–2050) + two-body Kepler solve
  และ perturbation ของ Jupiter–Saturn–Uranus (low-order, หลัง Schlyter)
- Solar terms / Li Chun: Newton solve บน apparent solar longitude
- Sidereal time, obliquity, Ascendant/Midheaven: สูตรมาตรฐาน

**การตรวจสอบ:** unit test `planets_at_j2000_compared_with_jpl_horizons` เทียบค่าลองจิจูด geocentric
apparent ecliptic กับ **NASA/JPL Horizons (DE441)** ณ 2000-01-01 12:00 UT:
Sun คลาดเคลื่อนประมาณ 0.002°, Moon ประมาณ 0.024°, ดาวเคราะห์ส่วนใหญ่ไม่กี่ลิปดา
และค่าที่มากที่สุดในชุดทดสอบนี้คือ **Saturn ประมาณ 0.07°** (tolerance ที่ตั้งไว้ 0.08°)

> ตำแหน่งเป็น **low-precision analytical ephemeris** ไม่ได้ทำ light-time/aberration correction
> ครบถ้วนสำหรับดาวเคราะห์ทุกดวง และไม่ควรใช้เป็น professional ephemeris
> หรือเวลามงคลที่ต้องการความละเอียดระดับลิปดา โดยเฉพาะเหตุการณ์ใกล้ขอบราศี/ขอบนักษัตร/ขอบ solar term
> หรือปีที่ห่างจาก ค.ศ. 1800–2050 มาก ๆ

### ข้อควรระวังเฉพาะแต่ละระบบ

- **BaZi**: Li Chun และขอบเดือนอาศัยตำแหน่งสุริยะ approximations; ผู้เกิดใกล้ขอบ solar term
  ควรรักษาเวลาเกิดให้แม่นยำ; `--true-solar-time` ใช้ longitude correction + equation of time
  (ไม่ได้รวม ΔT หรือ nutation เต็มรูปแบบ); วันเปลี่ยนตาม midnight เป็นค่าเริ่มต้น
- **Western**: ราศีเป็น tropical; Placidus ใช้ไม่ได้ในละติจูดขั้วโลก; aspects ใช้ orb คงที่;
  Moon phase คำนวณจาก elongation แบบง่าย; Porphyry ใช้ได้แม้ละติจูดสูง; essential dignity
  เป็นระบบดั้งเดิมห้าขั้น (modern outer-planet exaltations ไม่ได้ระบุ); transits
  ใช้เครื่องหมาย applying/separating จากการเคลื่อนที่ในช่วง 0.05 วัน; synastry นับเฉพาะ
  planet-to-planet (ไม่รวม house overlay/angles)
- **Vedic**: ayanamsa เป็น linear fit (ไม่ใช่ Swiss Ephemeris เต็มรูปแบบ) — ในปีที่ตรวจสอบ
  (2000, 2024, 2025) คลาดจากตารางอ้างอิงไม่เกินประมาณ 0.001°; KP/Raman ใช้ fixed offset
  จาก Lahiri (ไม่ใช่ค่า full ephemeris แยกต่างหาก); ใช้ mean node, whole-sign houses,
  Vaara ตามวันปฏิทินท้องถิ่น (ไม่ใช่ระบบอาทิตย์ขึ้น), Vimshottari ใช้ปี 365.2425 วัน;
  antardasha ทำถึงระดับ bhukti (ยังไม่ทำ pratyantar/sukshma/prana); Shodashavarga เป็น
  standard Parashari rules แต่บาง varga มีความเห็นต่างในตำรา
- **Human Design**: gate mapping ใช้ tropical longitude ตามมาตรฐาน Gate 41 = 2° Aquarius;
  node เป็น mean node; Type/Authority/Definition คำนวณจาก channel/center graph;
  cross ยังไม่ตั้งชื่อเป็นชื่อตำราและ variables ยังไม่ครบ; composite เป็น structural
  (ยังไม่จำแนก connection mechanics); transit overlay เป็นการรวม gate set แบบ static
  ไม่ได้คำนวณการเคลื่อนที่ต่อเนื่อง
- **Interpretation**: ข้อความทั้งหมดเป็น rule-based จากตาราง/เงื่อนไขในโค้ด ไม่ใช่ AI;
  Day Master strength เป็น heuristic ง่าย (ยังไม่มีการถ่วงน้ำหนักตามตำราเฉพาะ),
  yoga detector ครอบคลุมเฉพาะบางโยคะ, การตีความ aspect/placement เป็นแนวทางกว้าง ๆ;
  ไม่มี house overlay ใน synastry และไม่สามารถแทนการปรึกษาผู้เชี่ยวชาญได้
- **Quick report**: ฐานข้อมูลสถานที่ประกอบด้วย 77 จังหวัดของไทย (พิกัด approximate)
  และเมืองหลักที่ไม่มี DST; ไม่มีการปรับ DST และไม่ครอบคลุมทุกเมืองในโลก — สำหรับสถานที่อื่น
  หรือเวลาเกิดที่ต้อง precise ให้ใช้คำสั่งเต็มพร้อม `--lat/--lon/--tz`

---

## 6. โครงสร้างไฟล์สำคัญ

```text
crates/
  astro/src/
    time.rs          # CivilDateTime, Moment, UTC offset, Julian Day
    ephemeris.rs     # Sun, Moon, planets, nodes, solar terms, angles
    bazi.rs          # Four Pillars, Ten Gods, luck cycles, interactions, annual/monthly
    western.rs       # planets, Placidus/Porphyry/Equal/Whole-sign, aspects, dignities, moon phase
    transit.rs       # Western transits and synastry
    vedic.rs         # ayanamsa variants, grahas, nakshatra, Shodashavarga, drishti, dasha/antardasha
    human_design.rs  # gate wheel, channels, centers, type, authority, profile, composite/transit
    interpret/       # rule-based interpretation: mod, bazi, western, vedic, human_design
    places.rs        # offline place lookup for the quick report
    ../data/places.tsv  # 77 Thai provinces + selected cities
  calc/src/
    number.rs        # Rational + Number (exact arithmetic + f64 fallback)
    expr.rs          # Expr AST + display
    parser.rs        # tokenizer + recursive-descent parser
    eval.rs          # evaluator + built-in functions/constants
    simplify.rs      # simplify, expand, product/coefficient handling
    polynomial.rs    # multivariate polynomial + univariate helpers
    solve.rs         # polynomial solving, factorization, Durand–Kerner
    calculus.rs      # differentiation, integration, adaptive Simpson
    units.rs         # unit table + conversions
    number_theory.rs # Miller–Rabin, Pollard's rho, next prime
    natural.rs       # lightweight natural-language normalization + spoken operators
    engine.rs        # intent dispatch + CalcResult
  cli/src/main.rs    # subcommands, flag parsing, formatting, REPL
```

---

## 7. แผนพัฒนาต่อ

- **Astro**: timezone/DST database, optional Swiss Ephemeris backend, true node option,
  Fagan–Bradley/True Chitra ayanamsa, pratyantar/sukshma dasha, Jaimini/Ashtakavarga
- **BaZi**: เริ่มต้น/สิ้นสุด luck cycle ที่ละเอียดขึ้น, การให้คะแนน day master ที่ละเอียดกว่า heuristic,
  annual luck overlay, monthly interactions
- **Interpretation**: เพิ่มกฎตีความ/ข้อความให้ครอบคลุมมากขึ้น, ภาษาไทย–อังกฤษ, ปรับ synthesis
  ให้มีน้ำหนัก/ความสำคัญของแต่ละศาสตร์, และเพิ่ม test corpus สำหรับข้อความ
- **Western**: house systems เพิ่ม (Koch/Campanus/Regiomontanus), declinations, solar returns,
  progressions, composite/midpoint charts, angle contacts in synastry, ครบทั้ง house overlay
- **Human Design**: variables (PHS, Environment, Motivation, Perspective), ชื่อ incarnation cross,
  connection mechanics (electromagnetic/companionship/compromise), transit เป็นช่วงเวลา
- **Calc**: ระบบสมการเชิงเส้น, symbolic integration เพิ่ม (by parts, partial fractions, substitution),
  numeric solving ของสมการ non-polynomial, complex evaluator, matrices/vectors, base conversion,
  plotting, JSON output, HTTP/WebAssembly API
- **CLI**: `--json` output, config file, DST-aware timezone conversion, expand the quick-report
  place database, and export the quick report as HTML/PDF

---

## 8. License

MIT — ดู [`LICENSE`](LICENSE)

---

## 9. อ้างอิงและที่มา

- Jean Meeus, *Astronomical Algorithms* — สูตรตำแหน่งดวงอาทิตย์, obliquity, sidereal time,
  mean lunar node และการแปลง Julian Day
- Paul Schlyter, *Computing planetary positions* — ชุด perturbation ของ Moon และ
  Jupiter/Saturn/Uranus: <https://www.stjarnhimlen.se/comp/ppcomp.html>
- JPL Solar System Dynamics, *Keplerian Elements for Approximate Positions of the Planets*:
  <https://ssd.jpl.nasa.gov/planets/approx_pos.html>
- NASA/JPL Horizons API (DE441) — ใช้ตรวจสอบตำแหน่ง ณ J2000:
  <https://ssd.jpl.nasa.gov/horizons/>
- Vedara, *Lahiri Ayanamsha by Year 1900 to 2100* (Swiss Ephemeris 2.10.03, CC BY 4.0) —
  ใช้ fit ค่า Lahiri ayanamsa ในหัวข้อ Vedic: <https://vedara.me/data/lahiri-ayanamsha-by-year>
  (attribution: “Vedara (vedara.me), Vedic ephemeris datasets v1, CC BY 4.0”)
- การตรวจสอบ Human Design gate wheel และลำดับ 64 gates:
  <https://aizhanxing.com/wiki/modern/human-design-gates.html> และ Jovian Archive
  Mandala reference: <https://jovianarchive.com/pages/the-mandala-and-the-bodygraph-in-human-design>
- การตรวจสอบ BaZi day pillar 2000-01-01 = 己卯年 丙子月 戊午日:
  <https://www.huangli8.com/ganzhichaxun.php?d=1&m=1&y=2000>
- Rani Astro, *Ayanamsa Calculator: Lahiri, KP and Raman Values* — ใช้ anchor ค่า KP/Raman
  และค่าอ้างอิงรายปี: <https://raniastro.com/ayanamsa-calculator>
- Shodashavarga calculation rules (D1–D60) — ตรวจสอบกฎ D2/D3/D4/D7/D9/D10/D11/D12/D16/
  D20/D24/D27/D30/D40/D45/D60: <https://github.com/bidyashish/vedicpanchanga.com/blob/main/docs/calculations/charts-and-dashas.md>
- Graha drishti (Parashara special aspects; Rahu/Ketu schools differ):
  <https://parasara.net/learn/graha-drishti-aspects>
