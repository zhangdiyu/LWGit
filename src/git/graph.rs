use crate::git::CommitInfo;
use serde::Serialize;

/// Visual edge connecting a row to the next row in the commit graph.
#[derive(Debug, Clone, Serialize)]
pub struct GraphEdge {
    pub from_col: usize,
    pub to_col: usize,
    pub color_idx: usize,
    #[allow(dead_code)]
    pub is_merge_or_branch: bool,
}

/// Per-row layout computed for the JetBrains-style DAG commit graph.
#[derive(Debug, Clone, Serialize)]
pub struct GraphRow {
    pub commit_col: usize,
    pub commit_color: usize,
    pub incoming_edges: Vec<GraphEdge>,
    pub outgoing_edges: Vec<GraphEdge>,
    pub max_cols: usize,
}

#[derive(Debug, Clone)]
struct ActiveLane {
    expected_hash: String,
    color_idx: usize,
}

/// Computes a clean, compact, deterministic DAG lane layout for commits
/// ordered topologically (newest first, as returned by `git log --topo-order`).
pub fn compute_graph(commits: &[CommitInfo]) -> Vec<GraphRow> {
    let mut lanes: Vec<Option<ActiveLane>> = Vec::new();
    let mut next_color: usize = 0;
    let mut rows = Vec::with_capacity(commits.len());

    for commit in commits {
        // 1. Find all lanes currently expecting this commit hash.
        let matching_cols: Vec<usize> = lanes
            .iter()
            .enumerate()
            .filter_map(|(i, slot)| {
                slot.as_ref()
                    .filter(|l| l.expected_hash == commit.hash)
                    .map(|_| i)
            })
            .collect();

        // Pick primary column for this commit (leftmost matching lane, or first free slot).
        let (commit_col, commit_color) = if let Some(&first_col) = matching_cols.first() {
            let color = lanes[first_col].as_ref().unwrap().color_idx;
            (first_col, color)
        } else {
            let color = next_color;
            next_color = next_color.wrapping_add(1);
            if let Some(free_idx) = lanes.iter().position(|s| s.is_none()) {
                lanes[free_idx] = Some(ActiveLane {
                    expected_hash: commit.hash.clone(),
                    color_idx: color,
                });
                (free_idx, color)
            } else {
                let col = lanes.len();
                lanes.push(Some(ActiveLane {
                    expected_hash: commit.hash.clone(),
                    color_idx: color,
                }));
                (col, color)
            }
        };

        // 2. Build incoming edges (from top half of row into commit dot or passing straight through).
        let mut incoming_edges = Vec::new();
        for (col, slot) in lanes.iter().enumerate() {
            if let Some(lane) = slot {
                if lane.expected_hash == commit.hash {
                    incoming_edges.push(GraphEdge {
                        from_col: col,
                        to_col: commit_col,
                        color_idx: lane.color_idx,
                        is_merge_or_branch: col != commit_col,
                    });
                } else {
                    incoming_edges.push(GraphEdge {
                        from_col: col,
                        to_col: col,
                        color_idx: lane.color_idx,
                        is_merge_or_branch: false,
                    });
                }
            }
        }

        // Clear duplicate lanes that converged onto this commit.
        for &col in &matching_cols {
            if col != commit_col {
                lanes[col] = None;
            }
        }

        // 3. Route outgoing edges to parents (bottom half of row).
        let mut outgoing_edges = Vec::new();

        // First, keep all non-commit passing lanes intact.
        for (col, slot) in lanes.iter().enumerate() {
            if col != commit_col {
                if let Some(lane) = slot {
                    outgoing_edges.push(GraphEdge {
                        from_col: col,
                        to_col: col,
                        color_idx: lane.color_idx,
                        is_merge_or_branch: false,
                    });
                }
            }
        }

        if commit.parents.is_empty() {
            // Root commit: lane ends here.
            lanes[commit_col] = None;
        } else {
            // Primary parent continues straight down in `commit_col` (unless already tracked).
            let first_parent = &commit.parents[0];
            if let Some(existing_col) = lanes
                .iter()
                .enumerate()
                .find(|(i, s)| *i != commit_col && s.as_ref().is_some_and(|l| l.expected_hash == *first_parent))
                .map(|(i, _)| i)
            {
                // Merge our lane into the existing lane for first_parent.
                outgoing_edges.push(GraphEdge {
                    from_col: commit_col,
                    to_col: existing_col,
                    color_idx: commit_color,
                    is_merge_or_branch: true,
                });
                lanes[commit_col] = None;
            } else {
                lanes[commit_col] = Some(ActiveLane {
                    expected_hash: first_parent.clone(),
                    color_idx: commit_color,
                });
                outgoing_edges.push(GraphEdge {
                    from_col: commit_col,
                    to_col: commit_col,
                    color_idx: commit_color,
                    is_merge_or_branch: false,
                });
            }

            // Additional parents (merge commits) branch out to existing or new lanes.
            for parent_hash in commit.parents.iter().skip(1) {
                if let Some(existing_col) = lanes
                    .iter()
                    .enumerate()
                    .find(|(_, s)| s.as_ref().is_some_and(|l| l.expected_hash == *parent_hash))
                    .map(|(i, _)| i)
                {
                    let target_color = lanes[existing_col].as_ref().unwrap().color_idx;
                    outgoing_edges.push(GraphEdge {
                        from_col: commit_col,
                        to_col: existing_col,
                        color_idx: target_color,
                        is_merge_or_branch: true,
                    });
                } else {
                    let branch_color = next_color;
                    next_color = next_color.wrapping_add(1);
                    let target_col = if let Some(free_idx) = lanes.iter().position(|s| s.is_none()) {
                        lanes[free_idx] = Some(ActiveLane {
                            expected_hash: parent_hash.clone(),
                            color_idx: branch_color,
                        });
                        free_idx
                    } else {
                        let col = lanes.len();
                        lanes.push(Some(ActiveLane {
                            expected_hash: parent_hash.clone(),
                            color_idx: branch_color,
                        }));
                        col
                    };
                    outgoing_edges.push(GraphEdge {
                        from_col: commit_col,
                        to_col: target_col,
                        color_idx: branch_color,
                        is_merge_or_branch: true,
                    });
                }
            }
        }

        // Trim trailing empty lanes to keep width compact.
        while lanes.last().is_some_and(|s| s.is_none()) {
            lanes.pop();
        }

        let max_cols = lanes
            .len()
            .max(commit_col + 1)
            .max(
                incoming_edges
                    .iter()
                    .chain(outgoing_edges.iter())
                    .map(|e| e.from_col.max(e.to_col) + 1)
                    .max()
                    .unwrap_or(1),
            );

        rows.push(GraphRow {
            commit_col,
            commit_color,
            incoming_edges,
            outgoing_edges,
            max_cols,
        });
    }

    rows
}
