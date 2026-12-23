# LWGit

A lightweight, pure-native Windows Git client written in Rust (`eframe`/`egui`), modeled after **JetBrains Git** with a focus on fast commit inspection, DAG log visualization, multi-repository tabs, and code diffs.

## Features

- **JetBrains 4-Pane Git Log**
  - **Left**: Branches & Refs tree (Local with ahead/behind counts, Remote, Tags) with click-to-filter and right-click Checkout.
  - **Center**: Virtualized commit list with custom-painted **DAG commit graph**, ref pills (`HEAD`, Local, Remote, Tag), text/hash/author filters, keyboard `↑`/`↓` navigation, and commit actions (Checkout, New Branch, Cherry-Pick, Soft/Mixed/Hard Reset, Copy Hash/Message).
  - **Right**: Three independently resizable vertical panes — scrollable Commit Metadata/Message, Changed Files list (`A`/`M`/`D`/`R` with `+N -M` stats), and syntax-highlighted **Side-by-Side** (with draggable center divider) & **Unified** Diff Viewer (`F7` / `Shift+F7` hunk navigation).
- **Multi-Repository Tabs & Single-Instance IPC**: Open multiple repositories side by side in tabs (`+`, `×`, `Ctrl+Tab`, `Ctrl+W`) with persistent open-tab state; launching `LWGit.exe <repo>` from Explorer or CLI forwards directly into a new tab in the running window (use `--new-window` to force a separate window).
- **Windows 10 Explorer Context Menu (`lwgit_shell.dll`)**: Native Rust COM Shell Extension (`IShellExtInit` + `IContextMenu`, HKCU registration, no admin required). Walks up parent directories for `.git` and shows **`LWGit: Git Log`** only inside Git repositories. Install/uninstall via the in-app **`⚙ Shell`** menu or `--register-context-menu` / `--unregister-context-menu`.
- **Local Changes, Commit, Stashes, Branch Stats, File History & Blame**: Stage/Unstage files, Commit/Amend, Stash/Shelve (`-u`), Branch line stats, `--follow` file history, and color-striped Git Blame.
- **Antigravity MCP App Plugin (`lwgit-mcp` + `mcp_app/`)**: Embeds LWGit directly in Antigravity's side pane / sidebar with virtualized lists, resizable splitters, and one-click attaching commits or diffs to chat context.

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
