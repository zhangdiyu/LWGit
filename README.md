<p align="center">
  <img src="docs/images/hero-banner.jpg" alt="LWGit — Lightweight Native Windows Git Client" width="100%" />
</p>

<h1 align="center">LWGit</h1>

<p align="center">
  A lightweight, pure-native Windows Git client written in Rust (<code>eframe</code>/<code>egui</code>), modeled after <strong>JetBrains Git</strong> — featuring a fast DAG commit graph, multi-repository tabs, resizable panes, Windows Explorer context menu, and an embedded Antigravity MCP App plugin.
</p>

---

## Interface Preview

### 4-Pane JetBrains-Style Git Log & Side-by-Side Diff

![LWGit 4-Pane Git Log & Side-by-Side Diff](docs/images/git-log-preview.jpg)

### Windows 10 Explorer Context Menu & Antigravity Side-Pane Plugin

![LWGit Windows Explorer Context Menu & Antigravity MCP App Integration](docs/images/integration-preview.jpg)

---

## Features

- **JetBrains 4-Pane Git Log**
  - **Left**: Branches & Refs tree (Local with ahead/behind counts, Remote, Tags) with click-to-filter and right-click Checkout.
  - **Center**: Virtualized commit list with custom-painted **DAG commit graph**, ref pills (`HEAD`, Local, Remote, Tag), text/hash/author filters, keyboard `↑`/`↓` navigation, and commit actions (Checkout, New Branch, Cherry-Pick, Soft/Mixed/Hard Reset, Copy Hash/Message).
  - **Right**: Three independently resizable vertical panes — scrollable Commit Metadata/Message, Changed Files list (`A`/`M`/`D`/`R` with `+N -M` stats), and syntax-highlighted **Side-by-Side** (with draggable center divider) & **Unified** Diff Viewer (`F7` / `Shift+F7` hunk navigation).
- **Multi-Repository Tabs & Single-Instance IPC**: Open multiple repositories side by side in tabs (`+`, `×`, `Ctrl+Tab`, `Ctrl+W`) with persistent open-tab state; launching `LWGit.exe <repo>` from Explorer or CLI forwards directly into a new tab in the running window (use `--new-window` to force a separate window).
- **Windows 10 Explorer Context Menu (`lwgit_shell.dll`)**: Native Rust COM Shell Extension (`IShellExtInit` + `IContextMenu`, HKCU registration, no admin required). Walks up parent directories for `.git` and shows **`LWGit: Git Log`** only inside Git repositories. Install/uninstall via the in-app **`⚙ Shell`** menu or `--register-context-menu` / `--unregister-context-menu`.
- **Local Changes, Commit, Stashes, Branch Stats, File History & Blame**: Stage/Unstage files, Commit/Amend, Stash/Shelve (`-u`), Branch line stats, `--follow` file history, and color-striped Git Blame.
- **Antigravity MCP App Plugin (`lwgit-mcp` + `mcp_app/`)**: Embeds LWGit directly in Antigravity's side pane / sidebar with virtualized lists, resizable splitters, and one-click attaching commits or diffs to chat context.

---

## Architecture

```mermaid
flowchart LR
    Core["lwgit::git (Shared Rust Git Core)\nrunner • DAG graph • diff • branch stats"]
    Desktop["LWGit.exe\neframe/egui Native Desktop\nMulti-Repo Tabs + Named Pipe IPC"]
    Shell["lwgit_shell.dll\nWindows 10 COM Shell Extension\nUpward .git Lookup (HKCU)"]
    Mcp["lwgit-mcp.exe + mcp_app\nAntigravity MCP App Plugin\nVirtualized Side-Pane UI"]

    Core --> Desktop
    Core --> Mcp
    Shell -- "Right-click: LWGit: Git Log" --> Desktop
```

---

## Build & Run

```powershell
# Build LWGit.exe, lwgit-mcp.exe, and lwgit_shell.dll
cargo build --release --workspace

# Run desktop client
.\target\release\LWGit.exe E:\Path\To\Repo

# Register / unregister Windows Explorer context menu (HKCU, no admin required)
.\target\release\LWGit.exe --register-context-menu
.\target\release\LWGit.exe --unregister-context-menu
```

### Build Antigravity MCP App Frontend

```powershell
cd mcp_app
npm install
npm run build
```
