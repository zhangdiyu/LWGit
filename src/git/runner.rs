use crate::git::*;
use std::collections::HashMap;
use std::path::Path;
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

/// Git's well-known empty tree hash for diffing a full branch from scratch.
const EMPTY_TREE_HASH: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

fn git_cmd(repo_path: &str, args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new("git");
    cmd.current_dir(repo_path)
        .arg("-c")
        .arg("core.quotepath=false")
        .arg("-c")
        .arg("i18n.logOutputEncoding=UTF-8")
        .args(args);

    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = cmd
        .output()
        .map_err(|e| format!("Failed to run git: {e}"))?;

    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        Err(if !stderr.is_empty() { stderr } else { stdout })
    }
}

pub fn resolve_repo_root(path: &str) -> Result<String, String> {
    let out = git_cmd(path, &["rev-parse", "--show-toplevel"])?;
    let trimmed = out.trim();
    if trimmed.is_empty() {
        Err("Not a Git repository".into())
    } else {
        Ok(trimmed.replace('/', "\\"))
    }
}

pub fn load_snapshot(
    repo_path: &str,
    max_commits: usize,
    branch_filter: Option<&str>,
    path_filter: Option<&str>,
) -> Result<RepoSnapshot, String> {
    let root = resolve_repo_root(repo_path)?;
    let repo_name = Path::new(&root)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| root.clone());

    let current_branch = git_cmd(&root, &["symbolic-ref", "--short", "HEAD"])
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "HEAD (detached)".to_string());

    let head_hash = git_cmd(&root, &["rev-parse", "HEAD"])
        .map(|s| s.trim().to_string())
        .unwrap_or_default();

    let refs = load_refs(&root, &current_branch)?;
    let commits = load_commits(&root, max_commits, branch_filter, path_filter, &refs, &head_hash)?;
    let local_changes = load_local_changes(&root).unwrap_or_default();
    let stashes = load_stashes(&root).unwrap_or_default();

    Ok(RepoSnapshot {
        repo_path: root,
        repo_name,
        current_branch,
        refs,
        commits,
        local_changes,
        stashes,
    })
}

fn load_refs(repo_path: &str, current_branch: &str) -> Result<Vec<RefInfo>, String> {
    let fmt = "%(refname)\x1f%(refname:short)\x1f%(objectname)\x1f%(upstream:track)";
    let out = git_cmd(
        repo_path,
        &[
            "for-each-ref",
            "--sort=-committerdate",
            &format!("--format={fmt}"),
            "refs/heads",
            "refs/remotes",
            "refs/tags",
        ],
    )?;

    let mut refs = Vec::new();
    for line in out.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split('\x1f').collect();
        if parts.len() < 3 {
            continue;
        }
        let full_name = parts[0];
        let name = parts[1].to_string();
        let target_hash = parts[2].to_string();
        let track = parts.get(3).copied().unwrap_or("");

        if full_name.ends_with("/HEAD") {
            continue;
        }

        let kind = if full_name.starts_with("refs/heads/") {
            RefKind::LocalBranch
        } else if full_name.starts_with("refs/remotes/") {
            RefKind::RemoteBranch
        } else {
            RefKind::Tag
        };

        let is_current = kind == RefKind::LocalBranch && name == current_branch;
        let (ahead, behind) = parse_track_counts(track);

        refs.push(RefInfo {
            name,
            kind,
            target_hash,
            is_current,
            ahead,
            behind,
        });
    }

    Ok(refs)
}

fn parse_track_counts(track: &str) -> (usize, usize) {
    let mut ahead = 0;
    let mut behind = 0;
    let clean = track.trim().trim_start_matches('[').trim_end_matches(']');
    for part in clean.split(',') {
        let p = part.trim();
        if let Some(n) = p.strip_prefix("ahead ") {
            ahead = n.trim().parse().unwrap_or(0);
        } else if let Some(n) = p.strip_prefix("behind ") {
            behind = n.trim().parse().unwrap_or(0);
        }
    }
    (ahead, behind)
}

fn load_commits(
    repo_path: &str,
    max_commits: usize,
    branch_filter: Option<&str>,
    path_filter: Option<&str>,
    refs: &[RefInfo],
    head_hash: &str,
) -> Result<Vec<CommitInfo>, String> {
    let mut badge_map: HashMap<&str, Vec<RefBadge>> = HashMap::new();
    if !head_hash.is_empty() {
        badge_map.entry(head_hash).or_default().push(RefBadge {
            label: "HEAD".to_string(),
            kind: RefKind::Head,
        });
    }
    for r in refs {
        badge_map
            .entry(r.target_hash.as_str())
            .or_default()
            .push(RefBadge {
                label: r.name.clone(),
                kind: r.kind.clone(),
            });
    }

    let limit = format!("-n{max_commits}");
    let format = "--format=%H%x1f%h%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%s%x1f%b%x1e";

    let mut args = vec!["log", "--topo-order", &limit, format];
    if let Some(branch) = branch_filter {
        args.push(branch);
    } else {
        args.push("--all");
    }
    if let Some(pf) = path_filter.map(str::trim).filter(|s| !s.is_empty()) {
        args.push("--");
        args.push(pf);
    }

    let out = match git_cmd(repo_path, &args) {
        Ok(s) => s,
        Err(e) if e.contains("does not have any commits yet") => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };

    let mut commits = Vec::new();
    for record in out.split('\x1e') {
        let rec = record.trim_start_matches(['\n', '\r']);
        if rec.is_empty() {
            continue;
        }
        let fields: Vec<&str> = rec.split('\x1f').collect();
        if fields.len() < 7 {
            continue;
        }
        let hash = fields[0].trim().to_string();
        let short_hash = fields[1].trim().to_string();
        let parents = fields[2]
            .split_whitespace()
            .map(|s| s.to_string())
            .collect();
        let author_name = fields[3].to_string();
        let author_email = fields[4].to_string();
        let timestamp = fields[5].trim().parse::<i64>().unwrap_or(0);
        let subject = fields[6].trim().to_string();
        let body = fields.get(7).map(|s| s.trim().to_string()).unwrap_or_default();

        let ref_badges = badge_map.get(hash.as_str()).cloned().unwrap_or_default();

        commits.push(CommitInfo {
            hash,
            short_hash,
            parents,
            author_name,
            author_email,
            timestamp,
            subject,
            body,
            refs: ref_badges,
        });
    }

    Ok(commits)
}

/// Fast single-pass background loader for per-commit line stats (+add / -del / files).
pub fn load_commit_stats_map(
    repo_path: &str,
    max_commits: usize,
    branch_filter: Option<&str>,
) -> Result<HashMap<String, CommitStats>, String> {
    let limit = format!("-n{max_commits}");
    let mut args = vec![
        "log",
        "--topo-order",
        "--no-renames",
        "--shortstat",
        &limit,
        "--format=%x1e%H",
    ];
    if let Some(branch) = branch_filter {
        args.push(branch);
    } else {
        args.push("--all");
    }

    let out = git_cmd(repo_path, &args)?;
    let mut map = HashMap::new();

    for record in out.split('\x1e') {
        let mut lines = record.lines().map(|l| l.trim()).filter(|l| !l.is_empty());
        let Some(hash) = lines.next() else {
            continue;
        };
        let mut stats = CommitStats::default();
        if let Some(stat_line) = lines.next() {
            for part in stat_line.split(',') {
                let p = part.trim();
                let num = p
                    .split_whitespace()
                    .next()
                    .and_then(|n| n.parse::<usize>().ok())
                    .unwrap_or(0);
                if p.contains("file") {
                    stats.files_changed = num;
                } else if p.contains("insertion") {
                    stats.additions = num;
                } else if p.contains("deletion") {
                    stats.deletions = num;
                }
            }
        }
        map.insert(hash.to_string(), stats);
    }

    Ok(map)
}

/// Optimized single-call commit details loader (replaces 3 slow git calls with 1 fast pass).
/// Uses `--raw --numstat --no-renames` to avoid expensive O(N^2) rename detection.
pub fn load_commit_details(repo_path: &str, hash: &str) -> Result<CommitDetails, String> {
    let out = git_cmd(
        repo_path,
        &[
            "diff-tree",
            "--no-commit-id",
            "--raw",
            "--numstat",
            "-r",
            "--root",
            "--no-renames",
            "-m",
            "--first-parent",
            hash,
        ],
    )?;

    let (files, total_additions, total_deletions) = parse_raw_and_numstat(&out);

    Ok(CommitDetails {
        hash: hash.to_string(),
        total_additions,
        total_deletions,
        files,
    })
}

fn parse_raw_and_numstat(out: &str) -> (Vec<ChangedFile>, usize, usize) {
    let mut status_map: HashMap<String, FileStatus> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut stats_map: HashMap<String, (usize, usize)> = HashMap::new();

    for line in out.lines() {
        if line.is_empty() {
            continue;
        }
        if line.starts_with(':') {
            // Raw line: ":100644 100644 sha1 sha2 M\tpath"
            if let Some((meta, path_part)) = line.split_once('\t') {
                let code = meta.split_whitespace().last().unwrap_or("M");
                let path = path_part.trim().to_string();
                if !status_map.contains_key(&path) {
                    order.push(path.clone());
                }
                status_map.insert(path, FileStatus::from_code(code));
            }
        } else {
            // Numstat line: "add\tdel\tpath"
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() >= 3 {
                let add = parts[0].parse::<usize>().unwrap_or(0);
                let del = parts[1].parse::<usize>().unwrap_or(0);
                let path = parts[2].trim().to_string();
                let entry = stats_map.entry(path.clone()).or_insert((0, 0));
                entry.0 += add;
                entry.1 += del;
                if !status_map.contains_key(&path) {
                    order.push(path.clone());
                    status_map.insert(path, FileStatus::Modified);
                }
            }
        }
    }

    let mut total_add = 0;
    let mut total_del = 0;
    let mut files = Vec::with_capacity(order.len());
    for path in order {
        let status = status_map.get(&path).copied().unwrap_or(FileStatus::Modified);
        let (additions, deletions) = stats_map.get(&path).copied().unwrap_or((0, 0));
        total_add += additions;
        total_del += deletions;
        files.push(ChangedFile {
            path,
            old_path: None,
            status,
            additions,
            deletions,
        });
    }

    (files, total_add, total_del)
}

/// Aggregates line additions/deletions and unique changed files across N selected commits.
pub fn load_multi_commit_summary(
    repo_path: &str,
    hashes: &[String],
) -> Result<MultiCommitSummary, String> {
    if hashes.is_empty() {
        return Ok(MultiCommitSummary::default());
    }

    let mut args: Vec<&str> = vec![
        "show",
        "--format=",
        "--raw",
        "--numstat",
        "--no-renames",
        "--first-parent",
        "-m",
    ];
    for h in hashes {
        args.push(h.as_str());
    }

    let out = git_cmd(repo_path, &args)?;
    let (mut files, total_additions, total_deletions) = parse_raw_and_numstat(&out);
    files.sort_by(|a, b| (b.additions + b.deletions).cmp(&(a.additions + a.deletions)));

    Ok(MultiCommitSummary {
        hashes: hashes.to_vec(),
        total_additions,
        total_deletions,
        files,
    })
}

/// Computes total changed lines & full file list for a branch:
/// - If `base_branch` is Some(base): diffs `base...target` (net changes introduced by target since diverging from base).
/// - If `base_branch` is None: diffs empty tree -> `target` (all lines in branch) and counts all commits on branch.
pub fn load_branch_stats(
    repo_path: &str,
    target_branch: &str,
    base_branch: Option<&str>,
) -> Result<BranchStatsResult, String> {
    let (diff_range, rev_range) = match base_branch {
        Some(base) => (
            format!("{base}...{target_branch}"),
            format!("{base}..{target_branch}"),
        ),
        None => (
            format!("{EMPTY_TREE_HASH}..{target_branch}"),
            target_branch.to_string(),
        ),
    };

    let commit_count = git_cmd(repo_path, &["rev-list", "--count", &rev_range])
        .ok()
        .and_then(|s| s.trim().parse::<usize>().ok())
        .unwrap_or(0);

    let out = git_cmd(
        repo_path,
        &[
            "diff",
            "--raw",
            "--numstat",
            "--no-renames",
            &diff_range,
        ],
    )?;

    let (mut files, total_additions, total_deletions) = parse_raw_and_numstat(&out);
    files.sort_by(|a, b| (b.additions + b.deletions).cmp(&(a.additions + a.deletions)));

    Ok(BranchStatsResult {
        target_branch: target_branch.to_string(),
        base_branch: base_branch.map(|s| s.to_string()),
        commit_count,
        total_additions,
        total_deletions,
        files,
    })
}

pub fn load_branch_file_diff(
    repo_path: &str,
    target_branch: &str,
    base_branch: Option<&str>,
    file_path: &str,
) -> Result<DiffData, String> {
    let range = match base_branch {
        Some(base) => format!("{base}...{target_branch}"),
        None => format!("{EMPTY_TREE_HASH}..{target_branch}"),
    };
    let raw = git_cmd(
        repo_path,
        &[
            "diff",
            "--unified=4",
            "--no-color",
            "--no-renames",
            &range,
            "--",
            file_path,
        ],
    )?;
    Ok(parse_unified_diff(file_path, &raw))
}

pub fn load_commit_file_diff(
    repo_path: &str,
    hash: &str,
    file_path: &str,
) -> Result<DiffData, String> {
    let raw = git_cmd(
        repo_path,
        &[
            "show",
            "--format=",
            "--unified=4",
            "--no-color",
            "--no-renames",
            "--first-parent",
            "-m",
            hash,
            "--",
            file_path,
        ],
    )?;
    Ok(parse_unified_diff(file_path, &raw))
}

pub fn load_local_file_diff(
    repo_path: &str,
    file_path: &str,
    staged: bool,
    untracked: bool,
) -> Result<DiffData, String> {
    if untracked {
        let full = Path::new(repo_path).join(file_path);
        let bytes = std::fs::read(&full).map_err(|e| format!("Cannot read file: {e}"))?;
        if bytes.iter().take(4096).any(|&b| b == 0) {
            return Ok(DiffData {
                file_path: file_path.to_string(),
                is_binary: true,
                ..Default::default()
            });
        }
        let text = String::from_utf8_lossy(&bytes);
        let mut lines = Vec::new();
        let mut side_by_side = Vec::new();
        for (i, l) in text.lines().enumerate() {
            let lineno = i + 1;
            lines.push(DiffLine {
                kind: DiffLineKind::Added,
                old_lineno: None,
                new_lineno: Some(lineno),
                text: l.to_string(),
            });
            side_by_side.push(SideBySideRow {
                left_lineno: None,
                left_text: String::new(),
                left_kind: None,
                right_lineno: Some(lineno),
                right_text: l.to_string(),
                right_kind: Some(DiffLineKind::Added),
                is_hunk_header: false,
            });
        }
        return Ok(DiffData {
            file_path: file_path.to_string(),
            lines,
            side_by_side,
            hunk_indices: vec![0],
            sbs_hunk_indices: vec![0],
            is_binary: false,
        });
    }

    let mut args = vec!["diff", "--unified=4", "--no-color"];
    if staged {
        args.push("--cached");
    }
    args.push("--");
    args.push(file_path);

    let raw = git_cmd(repo_path, &args)?;
    Ok(parse_unified_diff(file_path, &raw))
}

pub fn load_stash_diff(repo_path: &str, stash_ref: &str) -> Result<DiffData, String> {
    let raw = git_cmd(
        repo_path,
        &["stash", "show", "-p", "--no-color", stash_ref],
    )?;
    Ok(parse_unified_diff(stash_ref, &raw))
}

pub fn parse_unified_diff(file_path: &str, raw: &str) -> DiffData {
    let mut lines = Vec::new();
    let mut hunk_indices = Vec::new();
    let mut old_line: usize = 0;
    let mut new_line: usize = 0;
    let mut in_hunk = false;
    let mut is_binary = false;

    for raw_line in raw.lines() {
        if raw_line.starts_with("Binary files ") || raw_line.starts_with("GIT binary patch") {
            is_binary = true;
            continue;
        }
        if raw_line.starts_with("@@ ") {
            in_hunk = true;
            let (o, n) = parse_hunk_header(raw_line);
            old_line = o;
            new_line = n;
            hunk_indices.push(lines.len());
            lines.push(DiffLine {
                kind: DiffLineKind::HunkHeader,
                old_lineno: None,
                new_lineno: None,
                text: raw_line.to_string(),
            });
            continue;
        }
        if !in_hunk {
            continue;
        }
        if let Some(rest) = raw_line.strip_prefix('+') {
            lines.push(DiffLine {
                kind: DiffLineKind::Added,
                old_lineno: None,
                new_lineno: Some(new_line),
                text: rest.to_string(),
            });
            new_line += 1;
        } else if let Some(rest) = raw_line.strip_prefix('-') {
            lines.push(DiffLine {
                kind: DiffLineKind::Deleted,
                old_lineno: Some(old_line),
                new_lineno: None,
                text: rest.to_string(),
            });
            old_line += 1;
        } else if let Some(rest) = raw_line.strip_prefix(' ') {
            lines.push(DiffLine {
                kind: DiffLineKind::Context,
                old_lineno: Some(old_line),
                new_lineno: Some(new_line),
                text: rest.to_string(),
            });
            old_line += 1;
            new_line += 1;
        }
    }

    let (side_by_side, sbs_hunk_indices) = build_side_by_side(&lines);

    DiffData {
        file_path: file_path.to_string(),
        lines,
        side_by_side,
        hunk_indices,
        sbs_hunk_indices,
        is_binary,
    }
}

fn parse_hunk_header(header: &str) -> (usize, usize) {
    let mut old_start = 1;
    let mut new_start = 1;
    for token in header.split_whitespace() {
        if let Some(rest) = token.strip_prefix('-') {
            if let Some(num) = rest.split(',').next() {
                if let Ok(v) = num.parse::<usize>() {
                    old_start = v;
                }
            }
        } else if let Some(rest) = token.strip_prefix('+') {
            if let Some(num) = rest.split(',').next() {
                if let Ok(v) = num.parse::<usize>() {
                    new_start = v;
                }
            }
        }
    }
    (old_start, new_start)
}

fn build_side_by_side(lines: &[DiffLine]) -> (Vec<SideBySideRow>, Vec<usize>) {
    let mut rows = Vec::new();
    let mut sbs_hunks = Vec::new();
    let mut i = 0;

    while i < lines.len() {
        match lines[i].kind {
            DiffLineKind::HunkHeader => {
                sbs_hunks.push(rows.len());
                rows.push(SideBySideRow {
                    left_lineno: None,
                    left_text: lines[i].text.clone(),
                    left_kind: Some(DiffLineKind::HunkHeader),
                    right_lineno: None,
                    right_text: String::new(),
                    right_kind: Some(DiffLineKind::HunkHeader),
                    is_hunk_header: true,
                });
                i += 1;
            }
            DiffLineKind::Context => {
                rows.push(SideBySideRow {
                    left_lineno: lines[i].old_lineno,
                    left_text: lines[i].text.clone(),
                    left_kind: Some(DiffLineKind::Context),
                    right_lineno: lines[i].new_lineno,
                    right_text: lines[i].text.clone(),
                    right_kind: Some(DiffLineKind::Context),
                    is_hunk_header: false,
                });
                i += 1;
            }
            DiffLineKind::Deleted | DiffLineKind::Added => {
                let mut dels = Vec::new();
                let mut adds = Vec::new();
                while i < lines.len() && lines[i].kind == DiffLineKind::Deleted {
                    dels.push(&lines[i]);
                    i += 1;
                }
                while i < lines.len() && lines[i].kind == DiffLineKind::Added {
                    adds.push(&lines[i]);
                    i += 1;
                }
                let max_len = dels.len().max(adds.len());
                for j in 0..max_len {
                    let d = dels.get(j);
                    let a = adds.get(j);
                    rows.push(SideBySideRow {
                        left_lineno: d.and_then(|l| l.old_lineno),
                        left_text: d.map(|l| l.text.clone()).unwrap_or_default(),
                        left_kind: d.map(|_| DiffLineKind::Deleted),
                        right_lineno: a.and_then(|l| l.new_lineno),
                        right_text: a.map(|l| l.text.clone()).unwrap_or_default(),
                        right_kind: a.map(|_| DiffLineKind::Added),
                        is_hunk_header: false,
                    });
                }
            }
        }
    }

    (rows, sbs_hunks)
}

pub fn load_local_changes(repo_path: &str) -> Result<Vec<LocalChange>, String> {
    let out = git_cmd(repo_path, &["status", "--porcelain=v1", "-uall"])?;
    let mut list = Vec::new();
    for line in out.lines() {
        if line.len() < 4 {
            continue;
        }
        let bytes = line.as_bytes();
        let x = bytes[0] as char;
        let y = bytes[1] as char;
        let mut path = line[3..].trim().to_string();
        if let Some((_, new_p)) = path.split_once(" -> ") {
            path = new_p.to_string();
        }
        let untracked = x == '?' && y == '?';
        let staged = !untracked && x != ' ';
        let unstaged = untracked || y != ' ';
        let status = if untracked {
            FileStatus::Untracked
        } else if x != ' ' {
            FileStatus::from_code(&x.to_string())
        } else {
            FileStatus::from_code(&y.to_string())
        };
        list.push(LocalChange {
            path,
            staged,
            unstaged,
            status,
        });
    }
    Ok(list)
}

pub fn load_stashes(repo_path: &str) -> Result<Vec<StashEntry>, String> {
    let out = git_cmd(
        repo_path,
        &["stash", "list", "--format=%gd%x1f%gs%x1f%ci"],
    )?;
    let mut entries = Vec::new();
    for line in out.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split('\x1f').collect();
        if parts.len() < 3 {
            continue;
        }
        let reference = parts[0].to_string();
        let raw_msg = parts[1];
        let (branch, message) = if let Some(rest) = raw_msg.strip_prefix("WIP on ") {
            if let Some((b, m)) = rest.split_once(": ") {
                (b.to_string(), m.to_string())
            } else {
                (String::new(), raw_msg.to_string())
            }
        } else if let Some(rest) = raw_msg.strip_prefix("On ") {
            if let Some((b, m)) = rest.split_once(": ") {
                (b.to_string(), m.to_string())
            } else {
                (String::new(), raw_msg.to_string())
            }
        } else {
            (String::new(), raw_msg.to_string())
        };

        entries.push(StashEntry {
            reference,
            branch,
            message,
            date: parts[2].chars().take(19).collect(),
        });
    }
    Ok(entries)
}

pub fn load_file_history(repo_path: &str, file_path: &str) -> Result<Vec<CommitInfo>, String> {
    let format = "--format=%H%x1f%h%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%s%x1f%b%x1e";
    let out = git_cmd(
        repo_path,
        &["log", "--follow", "-n200", format, "--", file_path],
    )?;

    let mut commits = Vec::new();
    for record in out.split('\x1e') {
        let rec = record.trim_start_matches(['\n', '\r']);
        if rec.is_empty() {
            continue;
        }
        let fields: Vec<&str> = rec.split('\x1f').collect();
        if fields.len() < 7 {
            continue;
        }
        commits.push(CommitInfo {
            hash: fields[0].trim().to_string(),
            short_hash: fields[1].trim().to_string(),
            parents: fields[2].split_whitespace().map(|s| s.to_string()).collect(),
            author_name: fields[3].to_string(),
            author_email: fields[4].to_string(),
            timestamp: fields[5].trim().parse::<i64>().unwrap_or(0),
            subject: fields[6].trim().to_string(),
            body: fields.get(7).map(|s| s.trim().to_string()).unwrap_or_default(),
            refs: Vec::new(),
        });
    }
    Ok(commits)
}

pub fn load_blame(
    repo_path: &str,
    file_path: &str,
    rev: Option<&str>,
) -> Result<Vec<BlameLine>, String> {
    let mut args = vec!["blame", "--porcelain"];
    if let Some(r) = rev {
        args.push(r);
    }
    args.push("--");
    args.push(file_path);

    let out = git_cmd(repo_path, &args)?;
    let mut result = Vec::new();
    let mut meta_cache: HashMap<String, (String, i64)> = HashMap::new();

    let mut cur_hash = String::new();
    let mut cur_lineno: usize = 0;
    let mut cur_author = String::new();
    let mut cur_time: i64 = 0;

    for line in out.lines() {
        if let Some(content) = line.strip_prefix('\t') {
            if !cur_hash.is_empty() {
                if cur_author.is_empty() {
                    if let Some((a, t)) = meta_cache.get(&cur_hash) {
                        cur_author = a.clone();
                        cur_time = *t;
                    }
                } else {
                    meta_cache.insert(cur_hash.clone(), (cur_author.clone(), cur_time));
                }
                let short_hash = cur_hash.chars().take(7).collect();
                result.push(BlameLine {
                    hash: cur_hash.clone(),
                    short_hash,
                    author: cur_author.clone(),
                    timestamp: cur_time,
                    lineno: cur_lineno,
                    content: content.to_string(),
                });
            }
            cur_author.clear();
            cur_time = 0;
        } else if let Some(a) = line.strip_prefix("author ") {
            cur_author = a.to_string();
        } else if let Some(t) = line.strip_prefix("author-time ") {
            cur_time = t.trim().parse().unwrap_or(0);
        } else {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 3
                && parts[0].len() == 40
                && parts[0].chars().all(|c| c.is_ascii_hexdigit())
            {
                cur_hash = parts[0].to_string();
                cur_lineno = parts[2].parse().unwrap_or(result.len() + 1);
            }
        }
    }

    Ok(result)
}

// --- Git Write / Action Helpers ---

pub fn fetch_all(repo_path: &str) -> Result<String, String> {
    git_cmd(repo_path, &["fetch", "--all", "--prune"])
}

pub fn pull_current(repo_path: &str) -> Result<String, String> {
    git_cmd(repo_path, &["pull"])
}

pub fn push_current(repo_path: &str) -> Result<String, String> {
    git_cmd(repo_path, &["push"])
}

pub fn checkout_ref(repo_path: &str, target: &str) -> Result<String, String> {
    git_cmd(repo_path, &["checkout", target])
}

pub fn create_branch(repo_path: &str, name: &str, start_point: &str) -> Result<String, String> {
    git_cmd(repo_path, &["checkout", "-b", name, start_point])
}

pub fn cherry_pick(repo_path: &str, hash: &str) -> Result<String, String> {
    git_cmd(repo_path, &["cherry-pick", hash])
}

pub fn reset_commit(repo_path: &str, mode: &str, hash: &str) -> Result<String, String> {
    git_cmd(repo_path, &["reset", mode, hash])
}

pub fn stage_file(repo_path: &str, path: &str) -> Result<String, String> {
    git_cmd(repo_path, &["add", "--", path])
}

pub fn unstage_file(repo_path: &str, path: &str) -> Result<String, String> {
    git_cmd(repo_path, &["restore", "--staged", "--", path])
        .or_else(|_| git_cmd(repo_path, &["reset", "HEAD", "--", path]))
}

pub fn stage_all(repo_path: &str) -> Result<String, String> {
    git_cmd(repo_path, &["add", "-A"])
}

pub fn unstage_all(repo_path: &str) -> Result<String, String> {
    git_cmd(repo_path, &["reset", "HEAD"])
}

pub fn commit_staged(repo_path: &str, message: &str, amend: bool) -> Result<String, String> {
    if amend {
        git_cmd(repo_path, &["commit", "--amend", "-m", message])
    } else {
        git_cmd(repo_path, &["commit", "-m", message])
    }
}

pub fn stash_push(repo_path: &str, message: &str, include_untracked: bool) -> Result<String, String> {
    let mut args = vec!["stash", "push"];
    if include_untracked {
        args.push("-u");
    }
    if !message.trim().is_empty() {
        args.push("-m");
        args.push(message.trim());
    }
    git_cmd(repo_path, &args)
}

pub fn stash_apply(repo_path: &str, stash_ref: &str) -> Result<String, String> {
    git_cmd(repo_path, &["stash", "apply", stash_ref])
}

pub fn stash_pop(repo_path: &str, stash_ref: &str) -> Result<String, String> {
    git_cmd(repo_path, &["stash", "pop", stash_ref])
}

pub fn stash_drop(repo_path: &str, stash_ref: &str) -> Result<String, String> {
    git_cmd(repo_path, &["stash", "drop", stash_ref])
}

pub fn discard_file(repo_path: &str, path: &str, untracked: bool) -> Result<String, String> {
    if untracked {
        git_cmd(repo_path, &["clean", "-f", "--", path])
    } else {
        git_cmd(repo_path, &["checkout", "--", path])
    }
}

pub fn reveal_in_explorer(repo_path: &str, rel_path: &str) {
    let full = Path::new(repo_path).join(rel_path.replace('/', "\\"));
    #[cfg(windows)]
    {
        if full.exists() {
            let _ = Command::new("explorer.exe")
                .arg(format!("/select,{}", full.display()))
                .spawn();
        } else {
            let _ = Command::new("explorer.exe").arg(repo_path).spawn();
        }
    }
}
