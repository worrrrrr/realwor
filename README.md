# Personal Agent System

ผู้ช่วยส่วนตัว **local-first** เขียนด้วย Rust: แชทที่จำบริบท เรียกใช้ tool จริง จำข้อมูลระยะยาว
จัดการงาน ค้นคลังความรู้ส่วนตัว (Second Brain) คำนวณคณิตศาสตร์ และคำนวณ/ตีความดวง
BaZi, Vedic, Western และ Human Design ได้ในระบบเดียว — มีทั้ง CLI, HTTP API, browser workspace
และเดสก์ท็อปแอป

โปรเจกต์นี้ต่อยอดจาก [Realwor](REALWOR.md) โดยเพิ่มชั้น agent, ฐานข้อมูล, tools, API และ UI
ส่วนเอนจินโหราศาสตร์ 4 แขนงและเครื่องคิดเลขยังอยู่ครบและใช้ได้ทั้งผ่าน `realwor` CLI และผ่าน agent

> **สถานะ:** ใช้งานได้จริง · ไม่มี dependency ภายนอกใน Cargo (JSON parser, domain model และ HTTP server เขียนเอง)
> ยังไม่มี scheduler/reminders และ streaming response

---

## สิ่งที่ทำได้

- **Chat ต่อเนื่อง** — เก็บ conversation และ messages ลงฐานข้อมูล JSON local
- **Tools 27 ตัว ใน 7 หมวด** — Core, Files, Commands, Web, Images, Interaction, Automation
- **Local agent (offline)** — จับ intent ภาษาไทย/อังกฤษแล้วเรียก tool ได้โดยไม่ต้องมี API key
- **LLM provider (optional)** — DeepSeek, OpenAI หรือ OpenAI-compatible (เช่น Ollama) พร้อม tool-calling loop
- **Second Brain** — คลัง note Markdown 4 หมวด (prompts / agents / skills / tools) + full-text search + starter library 9 note
- **Personal memory / Tasks / Agents / Profile** — fact, preference, event, goal, note, profile; todo/doing/done/cancelled; agent definitions 4 ตัว; ข้อมูลเกิดและพิกัดใช้เป็นค่าเริ่มต้นของ astrology tool
- **หลายช่องทาง** — `personal-agent` CLI, `agentd` HTTP API, browser workspace (SPA embedded), `personal-agent-desktop`

---

## โครงสร้าง Workspace

| Crate / Path | หน้าที่ |
| --- | --- |
| [`crates/core`](crates/core) | Shared foundation: JSON (ไม่มี dependency), error, time, ข้อความ, domain models, config |
| [`crates/database`](crates/database) | Local-first JSON store: conversations, memories, tasks, agents, profile, events, settings |
| [`crates/knowledge`](crates/knowledge) | Markdown Second Brain + full-text search + starter library ([README](crates/knowledge/README.md)) |
| [`crates/tools`](crates/tools) | Tool contracts และ implementations ทั้ง 27 ตัว |
| [`crates/agent`](crates/agent) | Agent orchestration, local intent engine, remote provider loop, `personal-agent` CLI |
| [`crates/api`](crates/api) | JSON HTTP API และ `agentd` binary |
| [`apps/desktop`](apps/desktop) | Desktop shell: เริ่ม engine/API, เปิด Chromium app window, single-instance และ lifecycle ([README](apps/desktop/README.md)) |
| [`apps/web`](apps/web) | Rust web package scaffold (ยังไม่ผูกเข้ากับ runtime) |
| [`web/`](web) | Browser workspace (HTML + CSS + vanilla JS, ไม่มี external CDN) embedded ใน `agentd` |
| [`crates/astro`](crates/astro) | Realwor astrology engines (BaZi, Vedic, Western, Human Design, interpretation) |
| [`crates/calc`](crates/calc) | Realwor exact/natural-language math engine |
| [`crates/cli`](crates/cli) | `realwor` CLI เดิมของ Realwor |

```text
CLI / HTTP API / Desktop (Chrome --app)
      │
      ▼
AgentEngine (agent)
  ├── Database (database)         state.json + backup
  ├── KnowledgeBase (knowledge)   brain/*.md
  └── ToolRegistry (tools)        Core / Files / Commands / Web / Images / Interaction / Automation
        ├── calc
        └── astro
```

---

## เริ่มต้นใช้งาน

ต้องมี Rust toolchain (พัฒนาและทดสอบด้วย `rustc 1.100.1`)
ส่วน browser tool และ desktop ต้องมี Chrome, Edge หรือ Chromium ในเครื่อง; web/LLM tools ใช้ `curl`

```bash
cargo build --release
```

| Binary | หน้าที่ |
| --- | --- |
| `target/release/personal-agent` | CLI + interactive chat |
| `target/release/agentd` | HTTP API server + browser workspace |
| `target/release/personal-agent-desktop` | เปิด workspace ในหน้าต่างแอปแยก |
| `target/release/realwor` | CLI เดิมของ Realwor (astro + calc) |

### Desktop app

```powershell
cargo run -p desktop
```

- เริ่ม agent engine + HTTP/UI server บน `127.0.0.1` ให้อัตโนมัติ แล้วเปิด workspace ในหน้าต่าง Chrome/Edge แบบ `--app`
- Data directory เริ่มต้น: `%LOCALAPPDATA%\PersonalAgent` (Windows), `~/Library/Application Support/PersonalAgent` (macOS), `$XDG_DATA_HOME/personal-agent` (Linux)
- Workspace เริ่มต้น: `Documents` ของผู้ใช้ — เปลี่ยนได้ด้วย `--workspace` หรือ `PERSONAL_AGENT_WORKSPACE`
- เปิดซ้ำจะใช้ server เดิม; ปิดหน้าต่างสุดท้ายแล้วหยุด server และออกเอง
- `--check` ตรวจ startup/health โดยไม่เปิดหน้าต่าง · `--no-open` รัน server อย่างเดียว · `--browser`/`PERSONAL_AGENT_BROWSER` ระบุ Chromium

รายละเอียด options และสถาปัตยกรรมอยู่ใน [apps/desktop/README.md](apps/desktop/README.md)

### Browser workspace (`agentd`)

```bash
agentd --home ./data --workspace ./project --port 8787
```

เปิด `http://127.0.0.1:8787/` — `agentd` serve `web/index.html`, `web/app.js` และ `web/styles.css`
จาก binary เดียวกัน (ไม่ต้อง build frontend)

- **Dashboard** — KPI, recent conversations, open tasks, recent activity, quick prompts
- **Chat** — เลือก agent, ส่งข้อความ, ดู tool trace และประวัติแชท
- **Tasks** — Kanban board 3 คอลัมน์ (drag & drop)
- **Agents** — ดู/สร้าง/แก้ไข/ลบ agent และเลือก tool ที่อนุญาต
- **Memories** — ค้นหา เพิ่ม แก้ไข ลบ
- **Knowledge** — ค้น Second Brain และอ่าน note แบบ Markdown
- **Profile / Settings** — ข้อมูลเกิดและพิกัด, runtime, API token, theme

UI เก็บเฉพาะ theme/view/agent/conversation ที่เลือก และ API token ใน `localStorage` — ข้อมูลจริงอยู่ในฐานข้อมูลของ `agentd`
รองรับ deep link เช่น `http://127.0.0.1:8787/#tasks`

### CLI (`personal-agent`)

```bash
# one-shot
personal-agent ask "solve x^2 - 5x + 6 = 0"
personal-agent ask "remember that I prefer concise answers in Thai"
personal-agent ask "what do you remember about concise answers?"
personal-agent ask "todo: buy milk"
personal-agent ask "my tasks"
personal-agent ask "bazi 1992-08-08 16:49"

# interactive chat (ไม่มีคำสั่ง = chat)
personal-agent
```

คำสั่งหลัก:

| คำสั่ง | หน้าที่ |
| --- | --- |
| `chat` | Interactive chat (ค่าเริ่มต้น) |
| `ask <message...>` | ถามหนึ่งครั้งแล้วพิมพ์คำตอบ |
| `agents [show <id>]` · `tools` | ดู agent definitions / tool ทั้งหมด |
| `conversations [show <id>]` | ดู conversation |
| `memories [list\|add\|search\|show\|delete]` | จัดการความจำ |
| `tasks [list\|add\|done\|delete\|status]` | จัดการงาน |
| `profile [show\|set <field> <value>\|preference <key> <value>]` | ดู/แก้โปรไฟล์ |
| `events [limit]` · `stats` | activity ล่าสุด / สถิติฐานข้อมูล |

Options ที่ใช้บ่อย: `--home <DIR>`, `--workspace <DIR>`, `--provider <NAME>`, `--model`, `--base-url`,
`--agent <ID>`, `--conversation <ID>`, `--trace`, `--json`

ในโหมด interactive: `/quit`, `/new`, `/agent <id>`, `/conversation <id>`, `/trace`, `/help`
และ agent ยังรองรับ slash commands เช่น `/tools`, `/calc`, `/astro`, `/remember`, `/memory`,
`/search`, `/task`, `/time`, `/profile`, `/name`, `/tool <name> <JSON>`

ตั้งโปรไฟล์เกิด (ใช้เป็นค่าเริ่มต้นของ astrology tool):

```bash
personal-agent profile set name Non
personal-agent profile set timezone +07:00
personal-agent profile set birth-date 1992-08-08
personal-agent profile set birth-time 16:49
personal-agent profile set latitude 6.5411
personal-agent profile set longitude 101.2804
personal-agent profile show
```

### ตัวอย่างคำสั่งกับ agent

| ต้องการ | ตัวอย่าง |
| --- | --- |
| คำนวณ | `solve x^2 - 5x + 6 = 0`, `integrate x^2 from 0 to 1`, `convert 10 km to miles` |
| ดูดวง | `bazi 1992-08-08 16:49`, `western astrology ...`, `vedic ...`, `human design ...`, `ดูดวง` |
| ค้นคลังความรู้ | `knowledge: research`, `/search prompt engineering` |
| จำ / ค้นความจำ | `remember that I prefer tea`, `จำว่าฉันชอบคำตอบสั้น ๆ`, `what do you remember about tea` |
| งาน | `todo: buy milk`, `my tasks`, `complete task task-...` |
| เวลา / โปรไฟล์ | `what time is it`, `who am i`, `my name is Alice` |
| เรียก tool ตรง | `/tool calculator {"query":"2+2"}`, `/tool read {"file_path":"README.md"}`, `/tool shell {"command":"git status"}` |

Workspace ของ file/shell/git tools กำหนดด้วย `--workspace <DIR>` หรือ `PERSONAL_AGENT_WORKSPACE`;
ค่าเริ่มต้นคือ current working directory

### Realwor CLI (`realwor`)

```bash
realwor calc "solve x^2 - 5x + 6 = 0"
realwor bazi --at "2000-01-01 12:00" --tz +00:00 --gender male
realwor western --at "1990-05-15 14:30" --tz +07:00 --lat 13.75N --lon 100.5E --houses placidus
realwor vedic --at "1990-05-15 14:30" --tz +07:00 --lat 13.75N --lon 100.5E --ayanamsa kp --vargas --antar
realwor humandesign --at "1990-05-15 14:30" --tz +07:00
realwor reading --at "1992-08-08 16:49" --tz +07:00 --lat 6.5411N --lon 101.2804E --gender male
realwor 08/08/1992 16.49 Yala ชาย     # one-line quick report
realwor places                          # รายชื่อสถานที่ในตัว
```

| คำสั่ง | หน้าที่ |
| --- | --- |
| `calc` | Calculator แบบ WolframAlpha: exact arithmetic, solve, derivative, integral, units, สถิติ, number theory (ไม่ใส่ query = REPL) |
| `bazi` | Four Pillars, Ten Gods, luck cycles, interactions, annual/monthly, `--true-solar-time`, `--zi-next-day` |
| `western` | ราศี tropical, houses (placidus/porphyry/equal/whole-sign), aspects, essential dignity, moon phase |
| `transits` · `synastry` | ดาวจรกับดวงเกิด / cross-aspects ระหว่างสองดวง |
| `vedic` | Ayanamsa (lahiri/kp/raman), nakshatra, Shodashavarga, Graha Drishti, Panchang, Vimshottari Dasha + Antardasha |
| `humandesign` (`hd`) | Bodygraph: type, authority, profile, definition, incarnation cross |
| `hdcomposite` · `hdtransit` | Composite สองดวง / transit overlay |
| `reading` | ตีความ rule-based ครบ 4 ระบบ + synthesis |
| `quick` | One-line report (วันที่ เวลา สถานที่ เพศ) + ภาคผลคำนวณเต็ม |

รายละเอียดเอนจิน ความแม่นยำ และข้อจำกัดทางโหราศาสตร์อยู่ใน [REALWOR.md](REALWOR.md)

---

## Tools (27 ตัว / 7 หมวด)

ทุก tool spec มี `category` และ `/api/tools` ส่ง catalogue กลับมาเป็นรายการพร้อมหมวด
`personal-assistant` ได้ทุก tool; agent อื่นได้ชุดที่จำกัดตามบทบาท แก้ไขได้ที่ Agents dialog หรือ `PUT /api/agents/:id`

| หมวด | Tools |
| --- | --- |
| **Core** | `calculator`, `astrology`, `knowledge_search`, `knowledge_get`, `memory_search`, `memory_save`, `tasks`, `time` |
| **Files** | `contents`, `read`, `glob`, `grep`, `edit`, `write`, `patch` |
| **Commands** | `shell` |
| **Web** | `webfetch`, `websearch` |
| **Images** | `image_generate` |
| **Interaction** | `question`, `skill` |
| **Automation** | `subagent`, `execute`, `sessions`, `worktrees`, `browser`, `extensions` |

| Tool | รายละเอียด |
| --- | --- |
| `calculator` | Calculator ของ Realwor (exact arithmetic, solve, derivative, integral, units, statistics, number theory, percentages) |
| `astrology` | `bazi`, `vedic`, `western`, `human_design` หรือ `reading`; ค่าเริ่มต้นจาก profile ได้ |
| `knowledge_search` · `knowledge_get` | Full-text search รองรับ `category:`, `tag:`, `status:`, `"phrase"`, `-exclude` / อ่าน note ตาม id |
| `memory_search` · `memory_save` | ค้นความจำระยะยาว (ไม่ใส่ query = รายการล่าสุด) / บันทึก fact, preference, event, goal, note, profile (เนื้อหาซ้ำอัปเดตแทน) |
| `tasks` · `time` | `list/create/update/complete/delete` / เวลา UTC และเวลาท้องถิ่นตาม timezone ของ profile |
| `contents` | ไฟล์/โฟลเดอร์เป็น tree ใต้ workspace (จำกัด depth/limit, ข้าม `target`/`node_modules` เว้นแต่ `all=true`) |
| `read` · `write` · `edit` | อ่าน UTF-8 พร้อมเลขบรรทัด (`offset`, `limit`; ปฏิเสธ binary) / สร้าง-แทนที่ไฟล์ / แทนที่ literal (ค่าเริ่มต้นต้องพบครั้งเดียว, `replace_all=true`) |
| `glob` · `grep` | glob (`*`, `?`, `[...]`, `**`, `{a,b}`) / regex (`.`, anchors, classes, `\d \w \s`, groups, alternation, quantifiers) + `include` filter |
| `patch` | patch หลายไฟล์: `*** Begin Patch` / Add / Update + hunks / Move to / Delete — ตรวจสอบก่อนเขียน |
| `shell` | รันด้วย `pwsh` (fallback PowerShell/cmd) หรือ `sh` พร้อม timeout, workdir, output จำกัด |
| `webfetch` · `websearch` | ดึง HTTP(S) ผ่าน curl + ตัด HTML เป็นข้อความ / ค้นเว็บผ่าน DuckDuckGo HTML + instant-answer fallback |
| `image_generate` | เรียก OpenAI-compatible image endpoint ถ้าตั้งค่าไว้; ไม่ตั้ง = local SVG poster (แจ้งชัดว่า fallback) |
| `question` · `skill` | สร้างคำถาม/ตัวเลือกให้ agent ถามผู้ใช้ / list-load-search skill จาก Second Brain |
| `subagent` · `execute` | delegate ให้ agent อื่นใน runtime (มี depth limit) / รัน tool หลายขั้นตามลำดับ (บังคับ permission + nesting limit) |
| `sessions` · `worktrees` | list/get/search/create/rename/delete conversation (`confirm=true`) / list/create/remove/prune/lock/unlock git worktrees |
| `browser` | เปิด URL ด้วย headless Chrome/Edge/Chromium: text, dom, links หรือ screenshot (ไม่ใช่ live click/type session) |
| `extensions` | catalogue ของ tool groups + Second Brain assets: list/tools/search/get/install_defaults (ยังไม่ execute third-party extension code) |

**ความปลอดภัยของ tools:** path ที่เป็น relative resolve จาก workspace; path นอก workspace ถูกปฏิเสธ
เว้นแต่ตั้ง `PERSONAL_AGENT_ALLOW_OUTSIDE_WORKSPACE=1` — `shell` เป็นคำสั่ง OS จริงและไม่ถูกจำกัดด้วย workspace
(แนะนำให้ตรวจ command ก่อนรัน; ตั้ง `PERSONAL_AGENT_DISABLE_SHELL=1` เพื่อปิดชั่วคราว)
browser ใช้ sandbox ปกติ; `PERSONAL_AGENT_BROWSER_NO_SANDBOX=1` ลด isolation — ใช้เมื่อจำเป็นเท่านั้น

---

## HTTP API

```bash
agentd --home ./data --workspace ./project --port 8787
# หรือ cargo run -p api --bin agentd -- --home ./data --port 8787

curl http://127.0.0.1:8787/api/health
curl -X POST http://127.0.0.1:8787/api/chat -H "Content-Type: application/json" \
  -d '{"message":"solve x^2 - 5x + 6 = 0"}'
```

| Method | Path | หน้าที่ |
| --- | --- | --- |
| GET | `/api/health` | สถานะ, version, provider |
| GET | `/api/tools` | tool specs พร้อม `category` |
| POST | `/api/tools/execute` | เรียก tool ตรง: `{"name":"calculator","input":{"query":"6*7"}}` |
| POST | `/api/chat` | `{"message":"...", "conversation_id"?, "agent_id"?}` → `conversation_id`, `message`, `agent_id`, `provider`, `model`, `tool_trace` |
| GET / POST | `/api/conversations` | list / create |
| GET / PUT / DELETE | `/api/conversations/:id` | ดู / แก้ title หรือ agent / ลบ |
| GET / POST | `/api/agents` | list / create |
| GET / PUT / DELETE | `/api/agents/:id` | ดู / แก้ / ลบ (`personal-assistant` ลบไม่ได้) |
| GET / PUT | `/api/profile` | ดู / แก้บาง field |
| GET / POST | `/api/memories` | list (หรือ `?q=...` search) / create |
| GET / PUT / DELETE | `/api/memories/:id` | ดู / แก้ / ลบ |
| GET / POST | `/api/tasks` | list (หรือ `?status=todo`) / create |
| GET / PUT / DELETE | `/api/tasks/:id` | ดู / แก้ / ลบ |
| POST | `/api/tasks/:id/complete` | ทำเครื่องหมาย done |
| GET | `/api/events` · `/api/stats` | activity ล่าสุด (`?limit=`) / สถิติฐานข้อมูล |
| GET | `/api/settings` | provider/model/data directory/workspace แบบไม่รวม secret |
| GET | `/api/knowledge` · `/api/knowledge/note?id=` | list หรือ search (`?q=`) / อ่าน note เต็ม |
| GET | `/`, `/index.html`, `/app.js`, `/styles.css` | browser workspace (embedded assets) |

**Security:** API bind `127.0.0.1` และไม่มี authentication โดยค่าเริ่มต้น — อย่าเปิดให้ network ภายนอก
ถ้าเปิดผ่าน reverse proxy ให้ตั้ง `PERSONAL_AGENT_API_TOKEN` แล้วส่ง `Authorization: Bearer <token>`
ทุก request (ยกเว้น OPTIONS); `PERSONAL_AGENT_CORS_ORIGIN` เฉพาะเมื่อต้องให้ origin อื่นเรียก API

---

## LLM Providers

### Local (ค่าเริ่มต้น)

`PERSONAL_AGENT_PROVIDER=local` — ไม่ต้องใช้ API key, ไม่มี network, เรียก tool ได้จริง
แต่ไม่ใช่ generative model; คำถามปลายเปิดจะได้คำอธิบายความสามารถและแนวทางใช้งาน

### DeepSeek / OpenAI / Ollama

```bash
# DeepSeek
$env:PERSONAL_AGENT_PROVIDER = "deepseek"
$env:DEEPSEEK_API_KEY = "sk-..."

# OpenAI
$env:PERSONAL_AGENT_PROVIDER = "openai"
$env:OPENAI_API_KEY = "sk-..."
# $env:PERSONAL_AGENT_MODEL = "gpt-4o-mini"

# OpenAI-compatible / Ollama
$env:PERSONAL_AGENT_PROVIDER = "ollama"
$env:PERSONAL_AGENT_BASE_URL = "http://127.0.0.1:11434/v1"
$env:PERSONAL_AGENT_MODEL = "llama3.1"
```

Remote provider ใช้ Chat Completions endpoint (`<base_url>/chat/completions`) และ function/tool calling
แบบ OpenAI; request ส่งด้วย `curl` (รองรับ HTTPS โดยไม่เพิ่ม dependency) ตั้งค่าผ่าน environment
หรือ flag ของ `personal-agent` (`--provider`, `--model`, `--base-url`) และ `agentd` (`--provider`)

| Variable | ค่าเริ่มต้น | หน้าที่ |
| --- | --- | --- |
| `PERSONAL_AGENT_HOME` | `./.personal-agent` | data directory |
| `PERSONAL_AGENT_WORKSPACE` | cwd | root ของ file/shell/git tools (หรือ `--workspace`) |
| `PERSONAL_AGENT_ALLOW_OUTSIDE_WORKSPACE` | — | `1` เพื่ออนุญาต file tools แตะ path นอก workspace |
| `PERSONAL_AGENT_DISABLE_SHELL` | — | `1` เพื่อปิด `shell` tool |
| `PERSONAL_AGENT_PROVIDER` | `local` | `local`, `deepseek`, `openai`, `openai-compatible`, `ollama` |
| `PERSONAL_AGENT_MODEL` | ตาม provider | model id |
| `PERSONAL_AGENT_BASE_URL` | ตาม provider | base URL ของ endpoint |
| `PERSONAL_AGENT_API_KEY` | — | API key (fallback: `DEEPSEEK_API_KEY`, `OPENAI_API_KEY`) |
| `PERSONAL_AGENT_HOST` / `PERSONAL_AGENT_PORT` | `127.0.0.1` / `8787` | ที่อยู่ของ `agentd` |
| `PERSONAL_AGENT_MAX_STEPS` | `6` | จำนวนรอบสูงสุดของ tool-calling loop |
| `PERSONAL_AGENT_TIMEOUT_SECS` | `60` | timeout ของ remote request |
| `PERSONAL_AGENT_API_TOKEN` | — | บังคับ bearer token ของ HTTP API |
| `PERSONAL_AGENT_CORS_ORIGIN` | — | เพิ่ม CORS headers ให้ origin ที่ระบุ |
| `PERSONAL_AGENT_IMAGE_API_URL` | — | full URL ของ OpenAI-compatible image endpoint |
| `PERSONAL_AGENT_IMAGE_PROVIDER` | — | เปิด remote image provider (เช่น `openai`); ไม่ตั้ง = local SVG |
| `PERSONAL_AGENT_IMAGE_BASE_URL` | ตาม provider | base URL ของ image endpoint |
| `PERSONAL_AGENT_IMAGE_MODEL` | `gpt-image-1` | image model |
| `PERSONAL_AGENT_IMAGE_API_KEY` | fallback main key | API key สำหรับ image provider |
| `PERSONAL_AGENT_BROWSER` | auto-detect | path ของ Chrome/Edge/Chromium |
| `PERSONAL_AGENT_BROWSER_NO_SANDBOX` | — | `1` เพื่อใช้ `--no-sandbox` ตั้งแต่ต้น |

> Remote provider จะได้รับ system prompt, บริบทโปรไฟล์, memories ที่ค้นได้, ประวัติแชท และผลลัพธ์
> ของ tool ที่ถูกเรียก — ตรวจสอบนโยบายความเป็นส่วนตัวของผู้ให้บริการก่อนใช้กับข้อมูลส่วนตัว

---

## ข้อมูลที่เก็บและความทนทาน

ค่าเริ่มต้นเก็บใน `./.personal-agent` (หรือตาม `PERSONAL_AGENT_HOME`):

```text
.personal-agent/
  state.json          conversations, memories, tasks, agents, profile, events, settings
  state.json.bak      สำเนาก่อนการเขียนครั้งล่าสุด
  brain/              prompts/ agents/ skills/ tools/ (*.md)
  .provider/          request/response ชั่วคราวของ remote provider (ลบหลังใช้)
  artifacts/images/   image_generate output
  artifacts/browser/  browser screenshots
  browser/profiles/   headless browser profiles (ลบหลังใช้)
  tmp/                request/response ชั่วคราวของ curl
```

- ทุกการแก้ไข `state.json` เขียนลงไฟล์ชั่วคราวแล้ว rename แบบ atomic พร้อม backup
- ถ้าอ่านไม่ได้ ระบบย้ายไปเป็น `state.corrupt-<timestamp>.json` แล้วเริ่มฐานข้อมูลใหม่ (ไม่ลบไฟล์เดิม)
- Starter knowledge 9 note ถูกคัดลอกเข้า `brain/` อัตโนมัติเมื่อเปิดครั้งแรก (ไม่เขียนทับ note ที่มีอยู่)
- Workspace default คือ working directory ที่เริ่ม process; ถ้า data directory อยู่ใน workspace
  file tools จะเห็น data directory นั้นด้วย — ควรตั้ง `PERSONAL_AGENT_WORKSPACE` แยกหากไม่ต้องการ

---

## การทดสอบ

```bash
cargo test --workspace
```

ชุดทดสอบครอบคลุม: Realwor (`astro`, `calc`, `realwor` CLI), `knowledge` (frontmatter, links, CRUD, search, starter library),
`core` (JSON, models, time), `database` (persistence, search, tasks, agents, events), `tools` (specs, glob/regex/HTML,
process timeout, extended integration: files, patch, shell, web, image, question/skill, sessions, execute/subagent,
worktrees, browser), `agent` (local chat, memory/tasks, astrology/knowledge, permissions, subagent, migration),
`api` (CRUD, chat, tools, profile, validation/error), `desktop` (CLI, paths, health probe, single-instance lock,
stale-lock recovery, Chromium `--app` args)

> บน Windows ถ้าการทดสอบสร้างโฟลเดอร์ temp ไม่ได้ ให้ชี้ `TEMP`/`TMP` ไปยังโฟลเดอร์ที่เขียนได้ก่อน:
> ```powershell
> $env:TEMP = (New-Item -ItemType Directory -Force .tmp).FullName
> $env:TMP = $env:TEMP
> cargo test --workspace
> ```
> หมายเหตุ: test `web_fetch_and_image_generation_work_locally` ต้องต่อเน็ตภายนอกและอาจล้มเป็นครั้งคราว (`curl (56)`)

---

## ข้อจำกัดที่ยังเหลือ

- Local provider เป็น rule/intent engine ไม่ใช่ generative model; tool ใหม่ ๆ ใช้ผ่าน `/tool` หรือ remote LLM
- ยังไม่มี scheduler/reminders, recurring tasks, calendar หรือ email
- Memory search เป็น keyword/importance ranking ยังไม่ใช่ embeddings/vector search
- Web UI ยังไม่มีหน้า Projects, global search ข้ามทุกประเภท และ streaming response (API ตอบเป็นก้อนเดียว)
- Timezone ของ astrology/time tool ใช้ fixed offset; ไม่มี DST database
- Database เป็น single-file JSON และ lock ภายใน process เดียว — ยังไม่เหมาะกับข้อมูลขนาดใหญ่หรือหลาย writer
- Remote provider ต้องมี `curl` และยังไม่รองรับ streaming
- Web tools ต้องมี `curl`; `browser` ต้องมี Chrome/Edge/Chromium; `websearch` ใช้ DuckDuckGo endpoint จึงอาจถูก rate-limit
- `shell` ทำงานบน OS จริงและไม่มี OS-level sandbox/permission model แยก
- File tools ถูกจำกัดใน workspace; `shell` ยังออกนอก workspace ได้หาก command อนุญาต
- `extensions` เป็น catalogue + starter-library installer ยังไม่โหลด/execute third-party extension code
- `browser` เป็น read/screenshot helper ไม่มี click/type หรือ live page session
- `image_generate` เป็น neural image model ก็ต่อเมื่อตั้งค่า image endpoint; ค่าเริ่มต้นเป็น SVG poster
- Desktop ใช้ Chrome/Edge/Chromium ที่มีในเครื่อง — ยังไม่มี bundled WebView, installer/MSI, system tray, native menu หรือ auto-update
- `apps/web` ยังเป็น Rust scaffold; web workspace ที่ใช้จริงคือ `web/`
- API เป็น single-user local system ไม่มีการแยกผู้ใช้/สิทธิ์ และไม่มี rate limiting
- Tool `astrology` ยังไม่เปิดคำสั่ง transits/synastry/hdcomposite/hdtransit (ยังอยู่ใน `realwor` CLI)

---

## License

MIT — ดู [`LICENSE`](LICENSE)
