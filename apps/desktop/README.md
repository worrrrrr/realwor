# Personal Agent Desktop

เดสก์ท็อปเชลล์แบบ native (Rust) สำหรับ Personal Agent System — เริ่ม agent engine,
HTTP API และ workspace UI จาก binary เดียว แล้วเปิด workspace ในหน้าต่างแอป
Chrome/Edge/Chromium แบบไม่มีแถบ address bar (`--app`)

## สิ่งที่แอปทำ

- เปิดฐานข้อมูล, knowledge base, memories, tasks, agents และ tools เดิมจาก `crates/*`
- serve web workspace ที่ embed อยู่ใน `crates/api` บน `127.0.0.1` โดยอัตโนมัติ
- เปิดหน้าต่างแอปแยกพร้อม browser profile เฉพาะของ Personal Agent
- ป้องกันการเปิด instance ซ้ำ: ถ้า server เดิมยังทำงาน จะเปิดหน้าต่างใหม่ชี้ไปที่ server นั้น
- เมื่อผู้ใช้ปิดหน้าต่างแอป กระบวนการ desktop จะจบและหยุด server ให้เอง
- เก็บ log ไว้ที่ `<data-dir>/desktop.log`
- ใช้เฉพาะ workspace crates (ไม่มี Cargo dependency ภายนอกเพิ่ม)

## Requirements

- Rust toolchain
- Chrome, Edge หรือ Chromium ในเครื่อง (หรือกำหนดด้วย `--browser` / `PERSONAL_AGENT_BROWSER`)
- Windows, macOS หรือ Linux ที่มีเบราว์เซอร์ดังกล่าว

## Build / Run

```powershell
cargo run -p desktop
```

หรือ build release:

```powershell
cargo build -p desktop --release
.\target\release\personal-agent-desktop.exe
```

ค่าเริ่มต้น:

- **Data directory**: `%LOCALAPPDATA%\PersonalAgent` บน Windows,
  `~/Library/Application Support/PersonalAgent` บน macOS,
  `$XDG_DATA_HOME/personal-agent` (или `~/.local/share/personal-agent`) บน Linux
- **Workspace**: โฟลเดอร์ `Documents` ของผู้ใช้ ถ้าไม่มีจะใช้ home directory
- **Port**: เลือกพอร์ตว่างอัตโนมัติบน `127.0.0.1`
- **Provider**: อ่านจาก `PERSONAL_AGENT_PROVIDER` (ค่าเริ่มต้น `local`)

## Options

| Option | ความหมาย |
| --- | --- |
| `--data-dir <DIR>`, `--home <DIR>` | เปลี่ยน app data directory |
| `--workspace <DIR>` | เปลี่ยน workspace ของ file/shell/git tools |
| `--port <PORT>` | ใช้พอร์ตที่กำหนด (0 = เลือกอัตโนมัติ) |
| `--provider <NAME>` | `local`, `deepseek`, `openai`, `openai-compatible`, `ollama` |
| `--browser <PATH>` | ระบุ Chrome/Edge/Chromium executable |
| `--no-open` | เริ่ม server อย่างเดียว ไม่เปิดหน้าต่าง |
| `--check` | เริ่ม server, ตรวจ `/api/health`, แล้วจบโปรเซส |
| `-h`, `--help` | แสดงวิธีใช้ |
| `-V`, `--version` | แสดง version |

ตัวอย่าง:

```powershell
# ใช้ข้อมูลทดสอบและ workspace ของโปรเจกต์นี้
.\target\release\personal-agent-desktop.exe `
  --data-dir .\target\desktop-data `
  --workspace . `
  --provider local

# ตรวจว่า engine + API start ได้โดยไม่เปิดหน้าต่าง
.\target\release\personal-agent-desktop.exe --check --data-dir .\target\desktop-check
```

## Data และ Lifecycle

```text
<data-dir>/
  state.json            conversations, memories, tasks, agents, profile, events, settings
  brain/                Second Brain markdown notes
  desktop.log           launcher/server log
  desktop.lock          running instance + port
  browser-profile/      persistent browser profile (theme/view/localStorage)
  artifacts/            generated images and browser screenshots
```

- `desktop.lock` เก็บ port และ PID เพื่อให้ launch ครั้งถัดไปใช้ server เดิมได้
- ถ้า process ถูกปิดแบบผิดปกติ lock จะค้าง; launch ครั้งถัดไปตรวจ health แล้วล้าง lock ที่ตายแล้ว
  ให้อัตโนมัติ (อาจใช้เวลาประมาณ 3 วินาที)
- `--no-open` เหมาะกับ debug หรือรันเป็น server; กด `Ctrl+C` เพื่อหยุด
- `--check` เหมาะกับ smoke test และไม่ทิ้ง lock file ไว้
- API bind ที่ `127.0.0.1` เท่านั้น และใช้ security model เดียวกับ `agentd`

## Environment

| Variable | ผล |
| --- | --- |
| `PERSONAL_AGENT_HOME` | ใช้แทน data directory |
| `PERSONAL_AGENT_WORKSPACE` | ใช้แทน workspace |
| `PERSONAL_AGENT_PROVIDER`, `PERSONAL_AGENT_MODEL`, `PERSONAL_AGENT_BASE_URL`, `PERSONAL_AGENT_API_KEY` | provider ของ remote LLM |
| `PERSONAL_AGENT_BROWSER` | ระบุ Chrome/Edge/Chromium executable |
| `PERSONAL_AGENT_BROWSER_NO_SANDBOX=1` | เพิ่ม `--no-sandbox` ให้ browser (ลด isolation; ใช้เมื่อจำเป็นเท่านั้น) |
| `PERSONAL_AGENT_API_TOKEN` | บังคับ bearer token ของ HTTP API (ถ้าตั้ง จะต้องตั้งค่า token ใน UI ด้วย) |

## Architecture

| Module | หน้าที่ |
| --- | --- |
| `src/cli.rs` | parse options และ help |
| `src/paths.rs` | หา/สร้าง OS app-data, workspace, log, lock และ browser profile |
| `src/instance.rs` | single-instance lock และ reuse server ที่ยัง alive |
| `src/net.rs` | HTTP health probe และ startup readiness |
| `src/window.rs` | ค้นหา Chromium และเปิดหน้าต่าง `--app` |
| `src/app.rs` | เริ่ม engine/server, จัดการ lifecycle และ shutdown |
| `src/log.rs` | append-only `desktop.log` |

`api::serve_listener` ถูกเพิ่มใน `crates/api` เพื่อให้ desktop bind listener เอง
(ได้ ephemeral port ที่แน่นอน) แล้วส่งต่อให้ API server โดยไม่มี race ระหว่าง bind กับ launch

## Tests

```powershell
cargo test -p desktop
cargo test --workspace
```

เทสต์ใน crate นี้ครอบคลุม:

- CLI parsing/validation
- directory resolution และการสร้างโฟลเดอร์
- health probe
- lock reuse / stale lock recovery
- Chromium `--app` argument construction

## ข้อจำกัด

- Desktop นี้ใช้ Chrome/Edge/Chromium ที่ติดตั้งในเครื่องเป็นหน้าต่างแอป
  ไม่ได้ bundle Chromium/WebView2 และไม่มี installer/MSI
- ยังไม่มี system tray, auto-update, native menu หรือ single-window state persistence
- ถ้าไม่มี Chromium จะต้องติดตั้งหรือกำหนด `--browser`/`PERSONAL_AGENT_BROWSER` ก่อน
- API/server ยังเป็น localhost single-user model เหมือน `agentd`
