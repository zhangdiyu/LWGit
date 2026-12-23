pub mod graph;
pub mod runner;

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum RefKind {
    Head,
    LocalBranch,
    RemoteBranch,
    Tag,
}

#[derive(Debug, Clone, Serialize)]
pub struct RefInfo {
    pub name: String,
    pub kind: RefKind,
    pub target_hash: String,
    pub is_current: bool,
    pub ahead: usize,
    pub behind: usize,
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct CommitStats {
    pub files_changed: usize,
    pub additions: usize,
    pub deletions: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct CommitInfo {
    pub hash: String,
    pub short_hash: String,
    pub parents: Vec<String>,
    pub author_name: String,
    pub author_email: String,
    pub timestamp: i64,
    pub subject: String,
    pub body: String,
    pub refs: Vec<RefBadge>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RefBadge {
    pub label: String,
    pub kind: RefKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum FileStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
    Untracked,
    Unknown,
}

impl FileStatus {
    pub fn from_code(c: &str) -> Self {
        match c.chars().next().unwrap_or(' ') {
            'A' => Self::Added,
            'M' => Self::Modified,
            'D' => Self::Deleted,
            'R' => Self::Renamed,
            'C' => Self::Copied,
            '?' => Self::Untracked,
            _ => Self::Unknown,
        }
    }

    pub fn badge(&self) -> &'static str {
        match self {
            Self::Added => "A",
            Self::Modified => "M",
            Self::Deleted => "D",
            Self::Renamed => "R",
            Self::Copied => "C",
            Self::Untracked => "?",
            Self::Unknown => "•",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ChangedFile {
    pub path: String,
    pub old_path: Option<String>,
    pub status: FileStatus,
    pub additions: usize,
    pub deletions: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct CommitDetails {
    pub hash: String,
    pub total_additions: usize,
    pub total_deletions: usize,
    pub files: Vec<ChangedFile>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct MultiCommitSummary {
    pub hashes: Vec<String>,
    pub total_additions: usize,
    pub total_deletions: usize,
    pub files: Vec<ChangedFile>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum BranchStatsMode {
    CompareToBase,
    FullBranch,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct BranchStatsResult {
    pub target_branch: String,
    pub base_branch: Option<String>,
    pub commit_count: usize,
    pub total_additions: usize,
    pub total_deletions: usize,
    pub files: Vec<ChangedFile>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum DiffLineKind {
    Context,
    Added,
    Deleted,
    HunkHeader,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub old_lineno: Option<usize>,
    pub new_lineno: Option<usize>,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SideBySideRow {
    pub left_lineno: Option<usize>,
    pub left_text: String,
    pub left_kind: Option<DiffLineKind>,
    pub right_lineno: Option<usize>,
    pub right_text: String,
    pub right_kind: Option<DiffLineKind>,
    pub is_hunk_header: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct DiffData {
    pub file_path: String,
    pub lines: Vec<DiffLine>,
    pub side_by_side: Vec<SideBySideRow>,
    pub hunk_indices: Vec<usize>,
    pub sbs_hunk_indices: Vec<usize>,
    pub is_binary: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct LocalChange {
    pub path: String,
    pub staged: bool,
    pub unstaged: bool,
    pub status: FileStatus,
}

#[derive(Debug, Clone, Serialize)]
pub struct StashEntry {
    pub reference: String, // e.g. "stash@{0}"
    pub branch: String,
    pub message: String,
    pub date: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct BlameLine {
    pub hash: String,
    pub short_hash: String,
    pub author: String,
    pub timestamp: i64,
    pub lineno: usize,
    pub content: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct RepoSnapshot {
    pub repo_path: String,
    pub repo_name: String,
    pub current_branch: String,
    pub refs: Vec<RefInfo>,
    pub commits: Vec<CommitInfo>,
    pub local_changes: Vec<LocalChange>,
    pub stashes: Vec<StashEntry>,
}
