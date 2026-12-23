use lwgit::git::{graph::compute_graph, runner};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

const APP_URI: &str = "ui://lwgit/app.html";
const APP_MIME: &str = "text/html;profile=mcp-app";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct SharedConfig {
    #[serde(default = "default_theme")]
    theme: Value,
    #[serde(default = "default_diff_mode")]
    diff_mode: Value,
    #[serde(default)]
    recent_repos: Vec<String>,
    #[serde(default = "default_max_commits")]
    max_commits: usize,
    #[serde(default)]
    open_repos: Vec<String>,
    #[serde(default)]
    active_repo_index: usize,
}

fn default_theme() -> Value {
    json!("Dark")
}
fn default_diff_mode() -> Value {
    json!("SideBySide")
}
fn default_max_commits() -> usize {
    2000
}

impl SharedConfig {
    fn path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("LWGit").join("config.json"))
    }

    fn load() -> Self {
        Self::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    fn save(&self) {
        if let Some(p) = Self::path() {
            if let Some(parent) = p.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Ok(json_str) = serde_json::to_string_pretty(self) {
                let _ = std::fs::write(p, json_str);
            }
        }
    }

    fn push_recent(&mut self, repo_path: &str) {
        self.recent_repos
            .retain(|p| !p.eq_ignore_ascii_case(repo_path));
        self.recent_repos.insert(0, repo_path.to_string());
        self.recent_repos.truncate(16);
        self.save();
    }
}

struct ServerConfig {
    app_html_path: Option<PathBuf>,
    desktop_exe_path: Option<PathBuf>,
}

impl ServerConfig {
    fn from_args() -> Self {
        let mut app_html_path = std::env::var_os("LWGIT_APP_HTML").map(PathBuf::from);
        let mut desktop_exe_path = std::env::var_os("LWGIT_DESKTOP_EXE").map(PathBuf::from);

        let args: Vec<String> = std::env::args().skip(1).collect();
        let mut i = 0;
        while i < args.len() {
            let a = &args[i];
            if let Some(v) = a.strip_prefix("--app-html=") {
                app_html_path = Some(PathBuf::from(v));
            } else if a == "--app-html" && i + 1 < args.len() {
                i += 1;
                app_html_path = Some(PathBuf::from(&args[i]));
            } else if let Some(v) = a.strip_prefix("--desktop-exe=") {
                desktop_exe_path = Some(PathBuf::from(v));
            } else if a == "--desktop-exe" && i + 1 < args.len() {
                i += 1;
                desktop_exe_path = Some(PathBuf::from(&args[i]));
            }
            i += 1;
        }

        Self {
            app_html_path,
            desktop_exe_path,
        }
    }

    fn read_app_html(&self) -> Result<String, String> {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(p) = &self.app_html_path {
            candidates.push(p.clone());
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                candidates.push(dir.join("app.html"));
                if let Some(parent) = dir.parent() {
                    candidates.push(parent.join("app.html"));
                }
            }
        }
        for c in &candidates {
            if c.is_file() {
                return std::fs::read_to_string(c)
                    .map_err(|e| format!("Failed to read {}: {e}", c.display()));
            }
        }
        Err(format!(
            "MCP App HTML not found (checked: {:?})",
            candidates
        ))
    }

    fn find_desktop_exe(&self) -> Option<PathBuf> {
        if let Some(p) = &self.desktop_exe_path {
            if p.is_file() {
                return Some(p.clone());
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let sibling = dir.join("LWGit.exe");
                if sibling.is_file() {
                    return Some(sibling);
                }
            }
        }
        None
    }
}

fn tool_ok(summary: String, structured: Value) -> Value {
    json!({
        "content": [{ "type": "text", "text": summary }],
        "structuredContent": structured,
        "isError": false
    })
}

fn tool_err(msg: String) -> Value {
    json!({
        "content": [{ "type": "text", "text": msg }],
        "structuredContent": { "error": msg },
        "isError": true
    })
}

fn handle_tools_list() -> Value {
    let app_only = json!({ "ui": { "visibility": ["app"] } });

    json!({
        "tools": [
            {
                "name": "open_lwgit",
                "title": "LWGit",
                "description": "Open the interactive LWGit Git Log, DAG graph, Diff Viewer, Local Changes, and Branch Stats app in Antigravity's side pane or full-page view.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "repo_path": {
                            "type": "string",
                            "description": "Optional path to a Git repository or subdirectory. Omit to open the most recent or currently active LWGit repository."
                        }
                    }
                },
                "_meta": {
                    "ui": { "resourceUri": APP_URI },
                    "com.google.antigravity/ui": {
                        "entrypoints": [
                            { "type": "aux_pane", "title": "LWGit", "hideFloatingComposer": true },
                            { "type": "global", "title": "LWGit" }
                        ]
                    }
                }
            },
            {
                "name": "lwgit_get_config",
                "title": "Get LWGit Config",
                "description": "Read LWGit open tabs and recent repositories.",
                "inputSchema": { "type": "object", "properties": {} },
                "_meta": app_only
            },
            {
                "name": "lwgit_save_open_repos",
                "title": "Save Open Repos",
                "description": "Persist open repository tabs and active tab index.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "open_repos": { "type": "array", "items": { "type": "string" } },
                        "active_repo_index": { "type": "integer" }
                    },
                    "required": ["open_repos", "active_repo_index"]
                },
                "_meta": app_only
            },
            {
                "name": "lwgit_load_repo",
                "title": "Load Git Repository",
                "description": "Load branches, commits, DAG graph layout, local changes, and stashes for a Git repository.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "max_commits": { "type": "integer" },
                        "branch_filter": { "type": "string" }
                    },
                    "required": ["repo_path"]
                },
                "_meta": app_only
            },
            {
                "name": "lwgit_commit_details",
                "title": "Load Commit Details",
                "description": "Load changed files and line stats for a commit.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "hash": { "type": "string" }
                    },
                    "required": ["repo_path", "hash"]
                },
                "_meta": app_only
            },
            {
                "name": "lwgit_commit_file_diff",
                "title": "Load Commit File Diff",
                "description": "Load unified and side-by-side diff for a file in a commit.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "hash": { "type": "string" },
                        "file_path": { "type": "string" }
                    },
                    "required": ["repo_path", "hash", "file_path"]
                },
                "_meta": app_only
            },
            {
                "name": "lwgit_local_file_diff",
                "title": "Load Local File Diff",
                "description": "Load diff for a staged, unstaged, or untracked local file.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "file_path": { "type": "string" },
                        "staged": { "type": "boolean" },
                        "untracked": { "type": "boolean" }
                    },
                    "required": ["repo_path", "file_path"]
                },
                "_meta": app_only
            },
            {
                "name": "lwgit_branch_stats",
                "title": "Load Branch Stats",
                "description": "Compute commit count and per-file line stats for a branch.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "target_branch": { "type": "string" },
                        "base_branch": { "type": "string" }
                    },
                    "required": ["repo_path", "target_branch"]
                },
                "_meta": app_only
            },
            {
                "name": "lwgit_branch_file_diff",
                "title": "Load Branch File Diff",
                "description": "Load diff for a single file across a branch comparison.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "target_branch": { "type": "string" },
                        "base_branch": { "type": "string" },
                        "file_path": { "type": "string" }
                    },
                    "required": ["repo_path", "target_branch", "file_path"]
                },
                "_meta": app_only
            },
            {
                "name": "lwgit_git_action",
                "title": "Run Git Action",
                "description": "Execute a Git action (stage, unstage, commit, fetch, pull, checkout, stash).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "action": { "type": "string" },
                        "target": { "type": "string" },
                        "message": { "type": "string" },
                        "amend": { "type": "boolean" },
                        "include_untracked": { "type": "boolean" }
                    },
                    "required": ["repo_path", "action"]
                },
                "_meta": app_only
            },
            {
                "name": "lwgit_open_desktop",
                "title": "Open in Desktop LWGit",
                "description": "Launch the native desktop LWGit.exe window for the specified repository.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" }
                    },
                    "required": ["repo_path"]
                },
                "_meta": app_only
            }
        ]
    })
}

fn str_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("Missing required argument: {key}"))
}

fn handle_tool_call(cfg: &ServerConfig, params: &Value) -> Value {
    let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));

    match name {
        "open_lwgit" => {
            let mut app_cfg = SharedConfig::load();
            let requested_raw = args
                .get("repo_path")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());

            let resolved_requested = requested_raw.as_deref().and_then(|p| {
                runner::resolve_repo_root(p).ok().or_else(|| {
                    if Path::new(p).exists() {
                        Some(p.to_string())
                    } else {
                        None
                    }
                })
            });

            if let Some(ref r) = resolved_requested {
                app_cfg.push_recent(r);
            }

            let open_repos: Vec<String> = app_cfg
                .open_repos
                .into_iter()
                .filter(|p| Path::new(p).exists())
                .collect();
            let recent_repos: Vec<String> = app_cfg
                .recent_repos
                .into_iter()
                .filter(|p| Path::new(p).exists())
                .collect();

            let summary = match &resolved_requested {
                Some(r) => format!("Opened LWGit for repository: {r}"),
                None => "Opened LWGit interactive Git viewer.".to_string(),
            };

            tool_ok(
                summary,
                json!({
                    "requestedRepo": resolved_requested,
                    "openRepos": open_repos,
                    "recentRepos": recent_repos,
                    "activeRepoIndex": app_cfg.active_repo_index,
                    "hasDesktopExe": cfg.find_desktop_exe().is_some()
                }),
            )
        }
        "lwgit_get_config" => {
            let app_cfg = SharedConfig::load();
            tool_ok(
                "Loaded LWGit config".into(),
                json!({
                    "openRepos": app_cfg.open_repos,
                    "recentRepos": app_cfg.recent_repos,
                    "activeRepoIndex": app_cfg.active_repo_index,
                    "hasDesktopExe": cfg.find_desktop_exe().is_some()
                }),
            )
        }
        "lwgit_save_open_repos" => {
            let mut app_cfg = SharedConfig::load();
            if let Some(arr) = args.get("open_repos").and_then(|v| v.as_array()) {
                app_cfg.open_repos = arr
                    .iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect();
            }
            if let Some(idx) = args.get("active_repo_index").and_then(|v| v.as_u64()) {
                app_cfg.active_repo_index = idx as usize;
            }
            app_cfg.save();
            tool_ok("Saved open repos".into(), json!({ "ok": true }))
        }
        "lwgit_load_repo" => {
            let repo_path = match str_arg(&args, "repo_path") {
                Ok(p) => p,
                Err(e) => return tool_err(e),
            };
            let max_commits = args
                .get("max_commits")
                .and_then(|v| v.as_u64())
                .map(|n| (n as usize).clamp(50, 2000))
                .unwrap_or(400);
            let branch_filter = args
                .get("branch_filter")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty());

            match runner::load_snapshot(repo_path, max_commits, branch_filter, None) {
                Ok(snap) => {
                    let mut app_cfg = SharedConfig::load();
                    app_cfg.push_recent(&snap.repo_path);
                    let graph = compute_graph(&snap.commits);
                    let summary = format!(
                        "Loaded {} ({} commits, {} local changes)",
                        snap.repo_name,
                        snap.commits.len(),
                        snap.local_changes.len()
                    );
                    tool_ok(
                        summary,
                        json!({
                            "snapshot": snap,
                            "graph": graph
                        }),
                    )
                }
                Err(e) => tool_err(e),
            }
        }
        "lwgit_commit_details" => {
            let repo_path = match str_arg(&args, "repo_path") {
                Ok(p) => p,
                Err(e) => return tool_err(e),
            };
            let hash = match str_arg(&args, "hash") {
                Ok(h) => h,
                Err(e) => return tool_err(e),
            };
            match runner::load_commit_details(repo_path, hash) {
                Ok(det) => tool_ok(
                    format!("Loaded {} changed files for {}", det.files.len(), hash),
                    json!({ "details": det }),
                ),
                Err(e) => tool_err(e),
            }
        }
        "lwgit_commit_file_diff" => {
            let repo_path = match str_arg(&args, "repo_path") {
                Ok(p) => p,
                Err(e) => return tool_err(e),
            };
            let hash = match str_arg(&args, "hash") {
                Ok(h) => h,
                Err(e) => return tool_err(e),
            };
            let file_path = match str_arg(&args, "file_path") {
                Ok(f) => f,
                Err(e) => return tool_err(e),
            };
            match runner::load_commit_file_diff(repo_path, hash, file_path) {
                Ok(diff) => tool_ok(
                    format!("Loaded diff for {file_path}"),
                    json!({ "diff": diff }),
                ),
                Err(e) => tool_err(e),
            }
        }
        "lwgit_local_file_diff" => {
            let repo_path = match str_arg(&args, "repo_path") {
                Ok(p) => p,
                Err(e) => return tool_err(e),
            };
            let file_path = match str_arg(&args, "file_path") {
                Ok(f) => f,
                Err(e) => return tool_err(e),
            };
            let staged = args.get("staged").and_then(|v| v.as_bool()).unwrap_or(false);
            let untracked = args
                .get("untracked")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            match runner::load_local_file_diff(repo_path, file_path, staged, untracked) {
                Ok(diff) => tool_ok(
                    format!("Loaded local diff for {file_path}"),
                    json!({ "diff": diff }),
                ),
                Err(e) => tool_err(e),
            }
        }
        "lwgit_branch_stats" => {
            let repo_path = match str_arg(&args, "repo_path") {
                Ok(p) => p,
                Err(e) => return tool_err(e),
            };
            let target_branch = match str_arg(&args, "target_branch") {
                Ok(b) => b,
                Err(e) => return tool_err(e),
            };
            let base_branch = args
                .get("base_branch")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty());
            match runner::load_branch_stats(repo_path, target_branch, base_branch) {
                Ok(stats) => tool_ok(
                    format!(
                        "Branch {target_branch}: {} commits, {} files",
                        stats.commit_count,
                        stats.files.len()
                    ),
                    json!({ "stats": stats }),
                ),
                Err(e) => tool_err(e),
            }
        }
        "lwgit_branch_file_diff" => {
            let repo_path = match str_arg(&args, "repo_path") {
                Ok(p) => p,
                Err(e) => return tool_err(e),
            };
            let target_branch = match str_arg(&args, "target_branch") {
                Ok(b) => b,
                Err(e) => return tool_err(e),
            };
            let file_path = match str_arg(&args, "file_path") {
                Ok(f) => f,
                Err(e) => return tool_err(e),
            };
            let base_branch = args
                .get("base_branch")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty());
            match runner::load_branch_file_diff(repo_path, target_branch, base_branch, file_path) {
                Ok(diff) => tool_ok(
                    format!("Loaded branch diff for {file_path}"),
                    json!({ "diff": diff }),
                ),
                Err(e) => tool_err(e),
            }
        }
        "lwgit_git_action" => {
            let repo_path = match str_arg(&args, "repo_path") {
                Ok(p) => p,
                Err(e) => return tool_err(e),
            };
            let action = match str_arg(&args, "action") {
                Ok(a) => a,
                Err(e) => return tool_err(e),
            };
            let target = args.get("target").and_then(|v| v.as_str()).unwrap_or("");
            let message = args.get("message").and_then(|v| v.as_str()).unwrap_or("");
            let amend = args.get("amend").and_then(|v| v.as_bool()).unwrap_or(false);
            let include_untracked = args
                .get("include_untracked")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);

            let res = match action {
                "fetch" => runner::fetch_all(repo_path),
                "pull" => runner::pull_current(repo_path),
                "push" => runner::push_current(repo_path),
                "checkout" => runner::checkout_ref(repo_path, target),
                "stage_file" => runner::stage_file(repo_path, target),
                "unstage_file" => runner::unstage_file(repo_path, target),
                "stage_all" => runner::stage_all(repo_path),
                "unstage_all" => runner::unstage_all(repo_path),
                "commit" => runner::commit_staged(repo_path, message, amend),
                "stash_push" => runner::stash_push(repo_path, message, include_untracked),
                "stash_apply" => runner::stash_apply(repo_path, target),
                "stash_pop" => runner::stash_pop(repo_path, target),
                "stash_drop" => runner::stash_drop(repo_path, target),
                other => Err(format!("Unsupported action: {other}")),
            };

            match res {
                Ok(out) => tool_ok(
                    format!("Action {action} completed"),
                    json!({ "ok": true, "output": out }),
                ),
                Err(e) => tool_err(e),
            }
        }
        "lwgit_open_desktop" => {
            let repo_path = match str_arg(&args, "repo_path") {
                Ok(p) => p,
                Err(e) => return tool_err(e),
            };
            let Some(exe) = cfg.find_desktop_exe() else {
                return tool_err("Desktop LWGit.exe not found".into());
            };
            match Command::new(&exe).arg(repo_path).spawn() {
                Ok(_) => tool_ok(
                    format!("Launched desktop LWGit for {repo_path}"),
                    json!({ "ok": true }),
                ),
                Err(e) => tool_err(format!("Failed to launch LWGit.exe: {e}")),
            }
        }
        other => tool_err(format!("Unknown tool: {other}")),
    }
}

fn main() {
    let cfg = ServerConfig::from_args();
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());

    for line_res in stdin.lock().lines() {
        let Ok(line) = line_res else {
            break;
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let Ok(req): Result<Value, _> = serde_json::from_str(trimmed) else {
            continue;
        };

        let id = req.get("id").cloned();
        let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

        // JSON-RPC notifications have no `id` and must not produce a response.
        let Some(req_id) = id else {
            continue;
        };

        let response = match method {
            "initialize" => {
                let proto = params
                    .get("protocolVersion")
                    .and_then(|v| v.as_str())
                    .unwrap_or("2025-03-26");
                json!({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "result": {
                        "protocolVersion": proto,
                        "capabilities": {
                            "tools": {},
                            "resources": {}
                        },
                        "serverInfo": {
                            "name": "lwgit-mcp",
                            "version": "0.2.0"
                        }
                    }
                })
            }
            "ping" => json!({ "jsonrpc": "2.0", "id": req_id, "result": {} }),
            "resources/list" => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "resources": [
                        {
                            "uri": APP_URI,
                            "name": "LWGit",
                            "description": "JetBrains-style Git Log, DAG graph, Diff Viewer, Local Changes, and Branch Stats",
                            "mimeType": APP_MIME,
                            "_meta": {
                                "ui": { "prefersBorder": false }
                            }
                        }
                    ]
                }
            }),
            "resources/read" => {
                let uri = params.get("uri").and_then(|v| v.as_str()).unwrap_or("");
                if uri != APP_URI {
                    json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "error": { "code": -32602, "message": format!("Unknown resource URI: {uri}") }
                    })
                } else {
                    match cfg.read_app_html() {
                        Ok(html) => json!({
                            "jsonrpc": "2.0",
                            "id": req_id,
                            "result": {
                                "contents": [{
                                    "uri": APP_URI,
                                    "mimeType": APP_MIME,
                                    "text": html
                                }]
                            }
                        }),
                        Err(err) => json!({
                            "jsonrpc": "2.0",
                            "id": req_id,
                            "error": { "code": -32603, "message": err }
                        }),
                    }
                }
            }
            "tools/list" => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": handle_tools_list()
            }),
            "tools/call" => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": handle_tool_call(&cfg, &params)
            }),
            _ => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "error": { "code": -32601, "message": format!("Method not found: {method}") }
            }),
        };

        if let Ok(s) = serde_json::to_string(&response) {
            let _ = writeln!(out, "{s}");
            let _ = out.flush();
        }
    }
}
