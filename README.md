# Ranway — Ultra-Lightweight Local Project Orchestrator

**Ranway** is a native Windows desktop orchestrator built with **Rust + Tauri v2 + SolidJS + SQLite** designed to launch, monitor, inspect, and explore any local software stack from a single frosted-glass workspace with minimal RAM & CPU footprint.

## Key Features

- **Universal Polyglot Project Catalog**: Link individual folders (`Ctrl+O`) or batch-scan directories (`Ctrl+Shift+O`) with automatic stack detection across HTML/CSS/JS Static, Next.js, Vite, Angular, Astro, Nuxt, TypeScript/Node/Bun, Rust/Tauri, Java/Spring Boot (Maven/Gradle), Python (FastAPI/Uvicorn/Django/Flask/Gradio), Go, Docker Compose, and `.bat`/`.cmd` scripts.
- **Zero-Node Rust Static Server**: Serves static HTML/CSS/JS sites directly from Rust/Tokio in `< 1 MB` RAM.
- **Zero Zombie Processes**: Every managed service runs inside a native **Win32 Job Object** (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) so stopping a stack cleanly terminates the entire child process tree.
- **Live Hardware & External Process Detection**: Real-time **CPU, RAM, GPU, and VRAM** telemetry plus automatic detection of already-running external dev servers (using native Win32 `GetExtendedTcpTable`, zero `netstat` subprocess overhead).
- **Simultaneous Multi-Project Launch**: Automatic TCP port conflict resolution (`PORT` / `--port` / `SERVER_PORT` injection) and optional embedded local reverse proxy (`http://<slug>.localhost:7777`).
- **Multi-Provider Databases**: Manage **PostgreSQL, MariaDB, MySQL, MongoDB, Redis/Valkey, and SQLite** via portable native Windows binaries (zero Docker/WSL2, zero Windows Services), Docker Compose / shared lightweight containers, or external endpoints. Before `docker compose up`, Ranway checks the database host port and, if a container outside the project already holds it, names that container and the commands to free it instead of failing with Docker's raw "port is already allocated".
- **Deep Project Inspector**:
  - **3D Architecture Modes**: **Graph 3D (Obsidian)** spherical force-directed node constellation, **System Blocks 3D**, and **Code City 3D** with unrestricted `360° × 360°` free look (Right/Left drag) and smooth 60 fps `WASD` + `Space/E/Q` 3D fly navigation.
  - **Built-in Code Explorer & Editor**: Collapsible file tree, full-project grep, virtualized syntax-highlighted viewer/editor (`Ctrl+S`), and image preview.
  - **REST API Explorer (Swagger / OpenAPI)**: Automatically discovers OpenAPI specs, Spring Boot controllers (with literal & empty DTO request examples), Next.js API routes, Express, NestJS, FastAPI, Flask, and Axum/Actix endpoints + live HTTP probe.
- **Modular Extensions & Platform REST API**: Toggle built-in modules or drop custom `extension.json` manifests into `extensions/`.
- **Native Windows 11 Frosted Acrylic UI**: Two clean translucent glass themes (**Dark** and **White**) with floating rounded containers, standalone Logs console, Eco Mode memory caps, and optional WebView2 System Tray hibernation (`~10 MB` idle RAM).

## Development & Build

### Prerequisites
- Windows 10/11 (x64)
- [Rust toolchain](https://rustup.rs/) (`cargo`, MSVC build tools)
- [Node.js](https://nodejs.org/) (v20+)

### Commands
```powershell
# Run core Rust unit & smoke tests
cargo test -p dock-core

# Typecheck and build the SolidJS frontend
npm --prefix ui install
npm --prefix ui run typecheck
npm --prefix ui run build

# Build optimized release binary + NSIS installer
npx tauri build --bundles nsis
```

### Launching Locally
Run `Launch-Ranway.cmd` or install via `target\release\bundle\nsis\Ranway_0.1.0_x64-setup.exe`.

## Data & Privacy
Ranway stores its local catalog SQLite database (`data/catalog.db`), portable database runtimes (`runtimes/db`), and custom extensions (`extensions/`) locally on your machine (`%LOCALAPPDATA%\Ranway`, or next to the workspace when a local `data/` directory is present). Nothing is sent to external servers.

## License

**Ranway** is licensed under the **[PolyForm Noncommercial License 1.0.0](LICENSE)** (`PolyForm-Noncommercial-1.0.0`).

- **Permitted**: Free for personal use, study, hobby projects, research, and noncommercial organizations.
- **Not permitted**: Any commercial use, resale, paid distribution, or commercial productization without explicit written permission from the author.
