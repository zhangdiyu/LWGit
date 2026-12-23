import {
  App,
  applyDocumentTheme,
  applyHostStyleVariables,
} from '@modelcontextprotocol/ext-apps';

const LANE_COLORS = [
  '#548af7', '#57965c', '#e8b339', '#b07cf7',
  '#e06c75', '#2bbac5', '#d19a66', '#98c379',
];

const app = new App({ name: 'LWGit', version: '0.2.0' }, {});

const state = {
  connected: false,
  canAttachContext: false,
  hasDesktopExe: false,
  recentRepos: [],
  tabs: [],
  activeTabIdx: 0,
  layout: {
    branchesW: 190,
    inspectorW: 440,
    msgH: 130,
    filesH: 170,
    localLeftW: 300,
    branchStatsLeftW: 340,
  },
};

function esc(s) {
  return String(s ?? '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

function normPath(p) {
  return String(p || '').trim().replace(/\//g, '\\').replace(/\\+$/, '').toLowerCase();
}

function fmtTime(ts) {
  if (!ts) return '';
  const d = new Date(ts * 1000);
  const pad = (n) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

function statusBadge(st) {
  switch (st) {
    case 'Added': return ['A', 'st-A'];
    case 'Modified': return ['M', 'st-M'];
    case 'Deleted': return ['D', 'st-D'];
    case 'Renamed': return ['R', 'st-R'];
    case 'Copied': return ['C', 'st-C'];
    case 'Untracked': return ['?', 'st-U'];
    default: return ['•', ''];
  }
}

function setStatus(text, isError = false) {
  const bar = document.getElementById('status-bar');
  const el = document.getElementById('status-text');
  if (bar) bar.classList.toggle('error', !!isError);
  if (el) el.textContent = text;
}

async function callTool(name, args = {}) {
  const res = await app.callServerTool({ name, arguments: args });
  if (res?.isError) {
    const msg = res?.content?.[0]?.text || res?.structuredContent?.error || `Tool ${name} failed`;
    throw new Error(msg);
  }
  return res?.structuredContent ?? {};
}

function activeTab() {
  return state.tabs[state.activeTabIdx] || null;
}

function persistTabs() {
  const open_repos = state.tabs.map((t) => t.snapshot?.repo_path || t.path);
  callTool('lwgit_save_open_repos', {
    open_repos,
    active_repo_index: state.activeTabIdx,
  }).catch(() => {});
}

/**
 * Lightweight 60fps virtualized list renderer.
 * Only mounts visible rows + overscan buffer, eliminating DOM bloat during scroll & resize.
 */
function mountVirtualList(scrollEl, totalCount, rowHeight, renderRow, onClick) {
  if (!scrollEl) return;
  scrollEl.innerHTML = `<div class="vlist-spacer" style="height:${totalCount * rowHeight}px"><div class="vlist-viewport"></div></div>`;
  const viewport = scrollEl.querySelector('.vlist-viewport');
  let lastStart = -1;
  let lastEnd = -1;
  let rafId = 0;

  const paint = (force = false) => {
    rafId = 0;
    const scrollTop = scrollEl.scrollTop;
    const viewH = scrollEl.clientHeight || 600;
    const overscan = 12;
    const start = Math.max(0, Math.floor(scrollTop / rowHeight) - overscan);
    const end = Math.min(totalCount, Math.ceil((scrollTop + viewH) / rowHeight) + overscan);
    if (!force && start === lastStart && end === lastEnd) return;
    lastStart = start;
    lastEnd = end;
    viewport.style.transform = `translate3d(0, ${start * rowHeight}px, 0)`;
    let html = '';
    for (let i = start; i < end; i++) {
      html += renderRow(i);
    }
    viewport.innerHTML = html;
  };

  scrollEl.addEventListener('scroll', () => {
    if (!rafId) rafId = requestAnimationFrame(() => paint(false));
  }, { passive: true });

  if (onClick) {
    viewport.addEventListener('click', onClick);
  }

  paint(true);
  return { refresh: () => paint(true) };
}

/**
 * 60fps rAF-throttled splitter drag handler.
 */
function attachSplitter(el, axis, onDelta) {
  if (!el) return;
  el.addEventListener('pointerdown', (e) => {
    e.preventDefault();
    el.classList.add('dragging');
    el.setPointerCapture(e.pointerId);
    let last = axis === 'x' ? e.clientX : e.clientY;
    let pendingDelta = 0;
    let rafId = 0;

    const flush = () => {
      rafId = 0;
      if (pendingDelta !== 0) {
        const d = pendingDelta;
        pendingDelta = 0;
        onDelta(d);
      }
    };

    const onMove = (ev) => {
      const cur = axis === 'x' ? ev.clientX : ev.clientY;
      pendingDelta += cur - last;
      last = cur;
      if (!rafId) rafId = requestAnimationFrame(flush);
    };

    const onUp = () => {
      if (rafId) {
        cancelAnimationFrame(rafId);
        flush();
      }
      el.classList.remove('dragging');
      el.removeEventListener('pointermove', onMove);
      el.removeEventListener('pointerup', onUp);
      el.removeEventListener('pointercancel', onUp);
    };

    el.addEventListener('pointermove', onMove);
    el.addEventListener('pointerup', onUp);
    el.addEventListener('pointercancel', onUp);
  });
}

async function openRepoTab(repoPath, activate = true) {
  const key = normPath(repoPath);
  const existing = state.tabs.findIndex(
    (t) => normPath(t.path) === key || normPath(t.snapshot?.repo_path) === key
  );
  if (existing >= 0) {
    if (activate) {
      state.activeTabIdx = existing;
      renderAll();
      await loadTabRepo(state.tabs[existing]);
    }
    return;
  }
  const tab = {
    path: repoPath,
    snapshot: null,
    graph: [],
    branchFilter: null,
    view: 'log',
    selectedHash: null,
    details: null,
    selectedFile: null,
    diff: null,
    diffMode: 'sbs',
    searchText: '',
    authorFilter: '',
    branchStats: null,
    branchTarget: '',
    branchBase: '',
    branchSelectedFile: null,
    commitMsg: '',
    amend: false,
    loading: true,
    _vCommitList: null,
  };
  state.tabs.push(tab);
  if (activate) state.activeTabIdx = state.tabs.length - 1;
  persistTabs();
  renderAll();
  await loadTabRepo(tab);
}

function closeRepoTab(idx) {
  if (idx < 0 || idx >= state.tabs.length) return;
  state.tabs.splice(idx, 1);
  if (state.tabs.length === 0) state.activeTabIdx = 0;
  else if (state.activeTabIdx >= state.tabs.length) state.activeTabIdx = state.tabs.length - 1;
  else if (idx < state.activeTabIdx) state.activeTabIdx--;
  persistTabs();
  renderAll();
}

async function loadTabRepo(tab) {
  tab.loading = true;
  setStatus(`Loading ${tab.path}...`);
  renderTabsBar();
  try {
    const data = await callTool('lwgit_load_repo', {
      repo_path: tab.snapshot?.repo_path || tab.path,
      max_commits: 400,
      branch_filter: tab.branchFilter || '',
    });
    tab.snapshot = data.snapshot;
    tab.graph = data.graph || [];
    tab.path = data.snapshot.repo_path;
    tab.loading = false;
    if (!tab.branchTarget) tab.branchTarget = data.snapshot.current_branch || '';
    if (!tab.branchBase) {
      const locals = (data.snapshot.refs || []).filter((r) => r.kind === 'LocalBranch').map((r) => r.name);
      tab.branchBase = locals.find((b) => b === 'main' || b === 'master') || locals[0] || '';
    }
    if (!state.recentRepos.some((r) => normPath(r) === normPath(tab.path))) {
      state.recentRepos.unshift(tab.path);
    }
    setStatus(
      `Loaded ${tab.snapshot.repo_name} (${tab.snapshot.commits.length} commits, ${tab.snapshot.local_changes.length} local changes)`
    );
    persistTabs();
    renderAll();

    if (tab.snapshot.commits.length > 0) {
      const targetHash =
        tab.selectedHash && tab.snapshot.commits.some((c) => c.hash === tab.selectedHash)
          ? tab.selectedHash
          : tab.snapshot.commits[0].hash;
      await selectCommit(tab, targetHash);
    }
  } catch (err) {
    tab.loading = false;
    setStatus(`Error: ${err.message}`, true);
    renderAll();
  }
}

async function selectCommit(tab, hash) {
  tab.selectedHash = hash;
  tab.details = null;
  tab.selectedFile = null;
  tab.diff = null;
  tab._vCommitList?.refresh();
  renderLogInspectorContent(tab);
  try {
    const data = await callTool('lwgit_commit_details', {
      repo_path: tab.snapshot.repo_path,
      hash,
    });
    if (tab.selectedHash !== hash) return;
    tab.details = data.details;
    renderLogInspectorContent(tab);
    if (tab.details?.files?.length > 0) {
      await selectCommitFile(tab, hash, tab.details.files[0].path);
    }
  } catch (err) {
    setStatus(`Commit details error: ${err.message}`, true);
  }
}

async function selectCommitFile(tab, hash, filePath) {
  tab.selectedFile = filePath;
  tab.diff = null;
  renderLogFilesAndDiff(tab);
  try {
    const data = await callTool('lwgit_commit_file_diff', {
      repo_path: tab.snapshot.repo_path,
      hash,
      file_path: filePath,
    });
    if (tab.selectedHash !== hash || tab.selectedFile !== filePath) return;
    tab.diff = data.diff;
    renderLogDiffOnly(tab);
  } catch (err) {
    setStatus(`Diff error: ${err.message}`, true);
  }
}

async function attachTextToChat(label, description, text) {
  if (!state.canAttachContext) return;
  try {
    await app.updateModelContext({
      content: [
        {
          type: 'text',
          text,
          _meta: {
            'com.google.antigravity/ui': { label, description },
          },
        },
      ],
    });
    setStatus(`Attached "${label}" to next Antigravity chat message`);
  } catch (err) {
    setStatus(`Attach failed: ${err.message}`, true);
  }
}

function renderGraphSvg(row, width) {
  if (!row) return `<svg class="commit-graph" width="16" height="24"></svg>`;
  const colX = (c) => 9 + c * 13;
  const cy = 12;
  let paths = '';
  for (const e of row.incoming_edges || []) {
    const col = LANE_COLORS[e.color_idx % LANE_COLORS.length];
    const x0 = colX(e.from_col);
    const x1 = colX(e.to_col);
    if (e.from_col === e.to_col) {
      paths += `<line x1="${x0}" y1="0" x2="${x1}" y2="${cy}" stroke="${col}" stroke-width="1.8"/>`;
    } else {
      paths += `<path d="M${x0} 0 C${x0} 6 ${x1} 6 ${x1} ${cy}" fill="none" stroke="${col}" stroke-width="1.8"/>`;
    }
  }
  for (const e of row.outgoing_edges || []) {
    const col = LANE_COLORS[e.color_idx % LANE_COLORS.length];
    const x0 = colX(e.from_col);
    const x1 = colX(e.to_col);
    if (e.from_col === e.to_col) {
      paths += `<line x1="${x0}" y1="${cy}" x2="${x1}" y2="24" stroke="${col}" stroke-width="1.8"/>`;
    } else {
      paths += `<path d="M${x0} ${cy} C${x0} 18 ${x1} 18 ${x1} 24" fill="none" stroke="${col}" stroke-width="1.8"/>`;
    }
  }
  const dotCol = LANE_COLORS[row.commit_color % LANE_COLORS.length];
  const cx = colX(row.commit_col);
  paths += `<circle cx="${cx}" cy="${cy}" r="4" fill="${dotCol}" stroke="var(--bg-win)" stroke-width="1.2"/>`;
  return `<svg class="commit-graph" width="${width}" height="24">${paths}</svg>`;
}

function mountDiffViewer(container, diff, diffMode, attachBtnHtml, onModeChange, onAttach) {
  if (!container) return;
  if (!diff) {
    container.innerHTML = `<div class="diff-toolbar"><span class="diff-filename" style="color:var(--fg-muted)">Diff Viewer</span></div>
      <div class="empty-state">Select a file to inspect its diff</div>`;
    return;
  }

  container.innerHTML = `
    <div class="diff-toolbar">
      <span class="diff-filename" title="${esc(diff.file_path)}">${esc(diff.file_path)}</span>
      <div class="toolbar-group">
        ${attachBtnHtml}
        <button class="btn sm ${diffMode === 'sbs' ? 'active' : ''}" data-diff-mode="sbs">Side-by-Side</button>
        <button class="btn sm ${diffMode === 'unified' ? 'active' : ''}" data-diff-mode="unified">Unified</button>
      </div>
    </div>
    <div class="scroll-both" id="diff-vscroll"></div>`;

  container.querySelectorAll('[data-diff-mode]').forEach((el) => {
    el.addEventListener('click', () => onModeChange(el.dataset.diffMode));
  });
  if (onAttach) {
    container.querySelector('[data-attach-diff]')?.addEventListener('click', onAttach);
  }

  const scrollEl = container.querySelector('#diff-vscroll');
  if (diff.is_binary) {
    scrollEl.innerHTML = `<div class="empty-state">Binary file changed (no text diff)</div>`;
    return;
  }
  if (!diff.lines || diff.lines.length === 0) {
    scrollEl.innerHTML = `<div class="empty-state">No textual changes</div>`;
    return;
  }

  const rowH = 18;
  if (diffMode === 'unified') {
    const lines = diff.lines;
    mountVirtualList(scrollEl, lines.length, rowH, (i) => {
      const l = lines[i];
      const cls = l.kind === 'Added' ? 'add' : l.kind === 'Deleted' ? 'del' : l.kind === 'HunkHeader' ? 'hunk' : '';
      const mark = l.kind === 'Added' ? '+' : l.kind === 'Deleted' ? '-' : l.kind === 'HunkHeader' ? '@' : ' ';
      const o = l.old_lineno != null ? String(l.old_lineno).padStart(4, ' ') : '    ';
      const n = l.new_lineno != null ? String(l.new_lineno).padStart(4, ' ') : '    ';
      return `<div class="diff-line diff-table ${cls}" style="height:${rowH}px"><span class="diff-gutter">${o} ${n} ${mark}</span><span>${esc(l.text)}</span></div>`;
    });
  } else {
    const rows = diff.side_by_side || [];
    mountVirtualList(scrollEl, rows.length, rowH, (i) => {
      const r = rows[i];
      if (r.is_hunk_header) {
        return `<div class="diff-line diff-table hunk" style="height:${rowH}px"><span style="padding:0 8px">${esc(r.left_text)}</span></div>`;
      }
      const lc = r.left_kind === 'Deleted' ? 'del' : r.left_kind == null ? 'empty' : '';
      const rc = r.right_kind === 'Added' ? 'add' : r.right_kind == null ? 'empty' : '';
      const lo = r.left_lineno != null ? r.left_lineno : '';
      const ro = r.right_lineno != null ? r.right_lineno : '';
      return `<div class="diff-sbs-row diff-table" style="height:${rowH}px">
        <div class="diff-sbs-cell ${lc}" style="width:calc(50% - 1px)"><span class="diff-sbs-gutter">${lo}</span><span>${esc(r.left_text)}</span></div>
        <div class="diff-sbs-div"></div>
        <div class="diff-sbs-cell ${rc}" style="width:calc(50% - 1px)"><span class="diff-sbs-gutter">${ro}</span><span>${esc(r.right_text)}</span></div>
      </div>`;
    });
  }
}

function renderTabsBar() {
  const el = document.getElementById('repo-tabs-bar');
  if (!el) return;
  el.innerHTML =
    state.tabs
      .map((t, i) => {
        const name = t.snapshot
          ? `${t.snapshot.repo_name} [${t.snapshot.current_branch}]`
          : t.path.split(/[\\/]/).filter(Boolean).pop() || t.path;
        return `<div class="repo-tab ${i === state.activeTabIdx ? 'active' : ''}" data-tab-idx="${i}" title="${esc(t.path)}">
          <span>${t.loading ? '⟳ ' : ''}${esc(name)}</span>
          <span class="close-x" data-close-idx="${i}" title="Close">×</span>
        </div>`;
      })
      .join('') +
    `<button class="btn sm" id="btn-add-tab" title="Open another repository">+</button>`;

  el.querySelectorAll('.repo-tab').forEach((node) => {
    node.addEventListener('click', (e) => {
      if (e.target.dataset.closeIdx !== undefined) return;
      state.activeTabIdx = Number(node.dataset.tabIdx);
      persistTabs();
      renderAll();
    });
  });
  el.querySelectorAll('.close-x').forEach((node) => {
    node.addEventListener('click', (e) => {
      e.stopPropagation();
      closeRepoTab(Number(node.dataset.closeIdx));
    });
  });
  document.getElementById('btn-add-tab')?.addEventListener('click', showOpenModal);
}

function renderToolbar() {
  const el = document.getElementById('toolbar');
  const tab = activeTab();
  const snap = tab?.snapshot;
  const changesCount = snap?.local_changes?.length ?? 0;

  el.innerHTML = `
    <div class="toolbar-group">
      <span class="brand">LWGit</span>
      <button class="btn sm" id="tb-open">📂 Open</button>
      ${snap ? `
        <button class="btn sm" id="tb-refresh">⟳ Refresh</button>
        <button class="btn sm" id="tb-fetch">↓ Fetch</button>
        <button class="btn sm" id="tb-pull">↙ Pull</button>
      ` : ''}
    </div>
    <div class="toolbar-group">
      ${snap ? `
        <button class="btn sm ${tab.view === 'log' ? 'active' : ''}" data-view="log">Git Log</button>
        <button class="btn sm ${tab.view === 'branch_stats' ? 'active' : ''}" data-view="branch_stats">Branch Stats</button>
        <button class="btn sm ${tab.view === 'local' ? 'active' : ''}" data-view="local">Commit (${changesCount})</button>
        ${state.hasDesktopExe ? `<button class="btn sm" id="tb-desktop" title="Open in native LWGit.exe">↗ Desktop</button>` : ''}
      ` : ''}
    </div>`;

  document.getElementById('tb-open')?.addEventListener('click', showOpenModal);
  document.getElementById('tb-refresh')?.addEventListener('click', () => tab && loadTabRepo(tab));
  document.getElementById('tb-fetch')?.addEventListener('click', () => runAction(tab, 'fetch'));
  document.getElementById('tb-pull')?.addEventListener('click', () => runAction(tab, 'pull'));
  document.getElementById('tb-desktop')?.addEventListener('click', () => {
    if (snap) callTool('lwgit_open_desktop', { repo_path: snap.repo_path }).catch((e) => setStatus(e.message, true));
  });
  el.querySelectorAll('[data-view]').forEach((b) => {
    b.addEventListener('click', () => {
      if (!tab) return;
      tab.view = b.dataset.view;
      renderAll();
    });
  });

  const sp = document.getElementById('status-path');
  if (sp) sp.textContent = snap ? snap.repo_path : '';
}

async function runAction(tab, action, extra = {}) {
  if (!tab?.snapshot) return;
  setStatus(`Running ${action}...`);
  try {
    await callTool('lwgit_git_action', { repo_path: tab.snapshot.repo_path, action, ...extra });
    setStatus(`${action}: Done`);
    if (action === 'commit') {
      tab.commitMsg = '';
      tab.amend = false;
    }
    await loadTabRepo(tab);
  } catch (err) {
    setStatus(`${action} failed: ${err.message}`, true);
  }
}

function renderLogDiffOnly(tab) {
  const diffHost = document.getElementById('pane-diff-host');
  if (!diffHost) return;
  const attachBtn = state.canAttachContext && tab.diff
    ? `<button class="btn sm" data-attach-diff="1" title="Attach this diff to next Antigravity message">📎 Attach Diff</button>`
    : '';
  mountDiffViewer(
    diffHost,
    tab.diff,
    tab.diffMode,
    attachBtn,
    (m) => { tab.diffMode = m; renderLogDiffOnly(tab); },
    () => {
      if (!tab.diff) return;
      const diffText = tab.diff.lines.slice(0, 400).map((l) => {
        const m = l.kind === 'Added' ? '+' : l.kind === 'Deleted' ? '-' : l.kind === 'HunkHeader' ? '' : ' ';
        return `${m}${l.text}`;
      }).join('\n');
      attachTextToChat(
        `Diff: ${tab.diff.file_path.split('/').pop()}`,
        `${tab.diff.file_path} (${tab.selectedHash?.slice(0, 7) || 'local'})`,
        `File: ${tab.diff.file_path}\nCommit: ${tab.selectedHash || 'Working Tree'}\n\n\`\`\`diff\n${diffText}\n\`\`\``
      );
    }
  );
}

function renderLogFilesAndDiff(tab) {
  const filesHdr = document.getElementById('pane-files-hdr');
  const filesScroll = document.getElementById('pane-files-scroll');
  if (filesHdr) {
    filesHdr.innerHTML = `<span>Changed Files ${tab.details ? `(${tab.details.files.length})` : ''}</span>
      ${tab.details ? `<span style="font-family:var(--font-mono)"><span class="st-A">+${tab.details.total_additions}</span> <span class="st-U">-${tab.details.total_deletions}</span></span>` : ''}`;
  }
  if (filesScroll) {
    if (!tab.details) {
      filesScroll.innerHTML = tab.selectedHash ? `<div class="empty-state">Loading files...</div>` : '';
    } else {
      const files = tab.details.files;
      mountVirtualList(
        filesScroll,
        files.length,
        22,
        (i) => {
          const f = files[i];
          const [b, cls] = statusBadge(f.status);
          return `<div class="file-row ${f.path === tab.selectedFile ? 'selected' : ''}" style="height:22px" data-file="${esc(f.path)}">
            <div class="file-left"><span class="${cls}" style="font-family:var(--font-mono);font-weight:700">${b}</span><span class="file-path ${cls}" title="${esc(f.path)}">${esc(f.path)}</span></div>
            <div class="file-stats">${f.additions ? `<span class="st-A">+${f.additions}</span>` : ''}${f.deletions ? `<span class="st-U">-${f.deletions}</span>` : ''}</div>
          </div>`;
        },
        (e) => {
          const row = e.target.closest('[data-file]');
          if (row) selectCommitFile(tab, tab.selectedHash, row.dataset.file);
        }
      );
    }
  }
  renderLogDiffOnly(tab);
}

function renderLogInspectorContent(tab) {
  const msgBox = document.getElementById('pane-msg-scroll');
  const snap = tab.snapshot;
  const selCommit = snap?.commits?.find((c) => c.hash === tab.selectedHash);
  if (msgBox) {
    const attachCommitBtn = state.canAttachContext && selCommit
      ? `<button class="btn sm" id="btn-attach-commit" title="Attach commit summary to next Antigravity message">📎 Attach</button>`
      : '';
    msgBox.innerHTML = selCommit ? `
      <div style="display:flex;justify-content:space-between;gap:8px;align-items:flex-start">
        <div class="commit-detail-subject">${esc(selCommit.subject)}</div>
        ${attachCommitBtn}
      </div>
      <div class="commit-detail-meta">
        <span style="font-family:var(--font-mono)">${esc(selCommit.short_hash)}</span>
        <span>${esc(selCommit.author_name)} &lt;${esc(selCommit.author_email)}&gt;</span>
        <span>${fmtTime(selCommit.timestamp)}</span>
        ${tab.details ? `<span class="st-A">+${tab.details.total_additions}</span><span class="st-U">-${tab.details.total_deletions}</span>` : ''}
      </div>
      ${selCommit.body ? `<div class="commit-detail-body">${esc(selCommit.body)}</div>` : ''}
    ` : `<div class="empty-state">Select a commit</div>`;

    document.getElementById('btn-attach-commit')?.addEventListener('click', () => {
      if (!selCommit) return;
      const filesText = (tab.details?.files || [])
        .map((f) => `- [${statusBadge(f.status)[0]}] ${f.path} (+${f.additions} -${f.deletions})`)
        .join('\n');
      const txt = `Commit ${selCommit.hash} (${selCommit.author_name}, ${fmtTime(selCommit.timestamp)})\nSubject: ${selCommit.subject}\n${selCommit.body ? `\n${selCommit.body}\n` : ''}\nChanged Files:\n${filesText}`;
      attachTextToChat(`Commit ${selCommit.short_hash}`, selCommit.subject, txt);
    });
  }
  renderLogFilesAndDiff(tab);
}

function mountCommitList(tab) {
  const snap = tab.snapshot;
  const listEl = document.getElementById('commit-list');
  const countEl = document.getElementById('commit-count');
  if (!listEl || !snap) return;

  const qText = tab.searchText.toLowerCase();
  const qAuth = tab.authorFilter.toLowerCase();
  const isUnfiltered = !qText && !qAuth;
  const filtered = [];
  snap.commits.forEach((c, idx) => {
    const okText = !qText || c.subject.toLowerCase().includes(qText) || c.hash.toLowerCase().includes(qText);
    const okAuth = !qAuth || c.author_name.toLowerCase().includes(qAuth) || c.author_email.toLowerCase().includes(qAuth);
    if (okText && okAuth) filtered.push({ c, g: tab.graph[idx] });
  });

  if (countEl) countEl.textContent = `${filtered.length} commits`;

  const maxLanes = isUnfiltered
    ? Math.min(8, Math.max(1, ...filtered.slice(0, 120).map((x) => x.g?.max_cols || 1)))
    : 1;
  const graphW = isUnfiltered ? Math.max(36, maxLanes * 13 + 12) : 16;

  tab._vCommitList = mountVirtualList(
    listEl,
    filtered.length,
    24,
    (i) => {
      const { c, g } = filtered[i];
      const pills = (c.refs || []).map((rf) => {
        const cls = rf.kind === 'Head' ? 'pill-head' : rf.kind === 'LocalBranch' ? 'pill-local' : rf.kind === 'RemoteBranch' ? 'pill-remote' : 'pill-tag';
        return `<span class="pill ${cls}">${esc(rf.label)}</span>`;
      }).join('');
      return `<div class="commit-row ${c.hash === tab.selectedHash ? 'selected' : ''}" data-hash="${esc(c.hash)}">
        ${renderGraphSvg(isUnfiltered ? g : null, graphW)}
        <div class="commit-msg-wrap">${pills}<span class="commit-subject">${esc(c.subject)}</span></div>
        <div class="commit-meta">
          <span class="commit-author">${esc(c.author_name)}</span>
          <span class="commit-date">${fmtTime(c.timestamp)}</span>
          <span class="commit-hash">${esc(c.short_hash)}</span>
        </div>
      </div>`;
    },
    (e) => {
      const row = e.target.closest('[data-hash]');
      if (row) selectCommit(tab, row.dataset.hash);
    }
  );
}

function renderLogView(container, tab) {
  const snap = tab.snapshot;
  const refs = snap.refs || [];
  const locals = refs.filter((r) => r.kind === 'LocalBranch');
  const remotes = refs.filter((r) => r.kind === 'RemoteBranch');
  const tags = refs.filter((r) => r.kind === 'Tag');

  container.innerHTML = `
    <div class="pane pane-branches" id="pane-branches" style="width:${state.layout.branchesW}px">
      <div class="section-hdr"><span>Branches</span></div>
      <div class="scroll-y">
        <div class="ref-item ${!tab.branchFilter ? 'active' : ''}" data-branch="">★ All Branches</div>
        <div class="ref-group-title">Local (${locals.length})</div>
        ${locals.map((r) => `
          <div class="ref-item ${r.is_current ? 'current' : ''} ${tab.branchFilter === r.name ? 'active' : ''}" data-branch="${esc(r.name)}" title="${esc(r.name)}">
            <span>${r.is_current ? '● ' : ''}${esc(r.name)}</span>
            ${r.ahead || r.behind ? `<span style="font-size:10px;opacity:0.75">${r.ahead ? `↑${r.ahead}` : ''}${r.behind ? `↓${r.behind}` : ''}</span>` : ''}
          </div>`).join('')}
        ${remotes.length ? `<div class="ref-group-title">Remote (${remotes.length})</div>` +
          remotes.slice(0, 80).map((r) => `<div class="ref-item ${tab.branchFilter === r.name ? 'active' : ''}" data-branch="${esc(r.name)}" title="${esc(r.name)}">${esc(r.name)}</div>`).join('') : ''}
        ${tags.length ? `<div class="ref-group-title">Tags (${tags.length})</div>` +
          tags.slice(0, 50).map((r) => `<div class="ref-item ${tab.branchFilter === r.name ? 'active' : ''}" data-branch="${esc(r.name)}" title="${esc(r.name)}">🏷 ${esc(r.name)}</div>`).join('') : ''}
      </div>
    </div>
    <div class="splitter-v" id="split-left"></div>
    <div class="pane pane-center">
      <div class="filter-bar">
        <input id="filter-text" type="text" placeholder="Filter message or hash..." value="${esc(tab.searchText)}" style="width:180px" />
        <input id="filter-author" type="text" placeholder="Author..." value="${esc(tab.authorFilter)}" style="width:100px" />
        <span id="commit-count" style="margin-left:auto;color:var(--fg-muted);font-size:11px"></span>
      </div>
      <div class="scroll-y" id="commit-list"></div>
    </div>
    <div class="splitter-v" id="split-right"></div>
    <div class="pane pane-inspector" id="pane-inspector" style="width:${state.layout.inspectorW}px">
      <div class="pane" id="pane-msg" style="height:${state.layout.msgH}px;flex-shrink:0">
        <div class="scroll-y commit-detail-box" id="pane-msg-scroll"></div>
      </div>
      <div class="splitter-h" id="split-msg"></div>
      <div class="pane" id="pane-files" style="height:${state.layout.filesH}px;flex-shrink:0">
        <div class="section-hdr" id="pane-files-hdr"></div>
        <div class="scroll-y" id="pane-files-scroll"></div>
      </div>
      <div class="splitter-h" id="split-files"></div>
      <div class="pane" id="pane-diff-host" style="flex:1;min-height:80px;background:var(--bg-win)"></div>
    </div>`;

  // Wire rAF-throttled splitters
  const pBranches = document.getElementById('pane-branches');
  const pInspector = document.getElementById('pane-inspector');
  const pMsg = document.getElementById('pane-msg');
  const pFiles = document.getElementById('pane-files');

  attachSplitter(document.getElementById('split-left'), 'x', (dx) => {
    state.layout.branchesW = Math.max(120, Math.min(500, state.layout.branchesW + dx));
    pBranches.style.width = `${state.layout.branchesW}px`;
  });
  attachSplitter(document.getElementById('split-right'), 'x', (dx) => {
    state.layout.inspectorW = Math.max(240, Math.min(window.innerWidth - 260, state.layout.inspectorW - dx));
    pInspector.style.width = `${state.layout.inspectorW}px`;
  });
  attachSplitter(document.getElementById('split-msg'), 'y', (dy) => {
    state.layout.msgH = Math.max(55, Math.min(420, state.layout.msgH + dy));
    pMsg.style.height = `${state.layout.msgH}px`;
  });
  attachSplitter(document.getElementById('split-files'), 'y', (dy) => {
    state.layout.filesH = Math.max(65, Math.min(480, state.layout.filesH + dy));
    pFiles.style.height = `${state.layout.filesH}px`;
  });

  // Wire interactions
  container.querySelectorAll('[data-branch]').forEach((el) => {
    el.addEventListener('click', () => {
      tab.branchFilter = el.dataset.branch || null;
      loadTabRepo(tab);
    });
  });
  document.getElementById('filter-text')?.addEventListener('input', (e) => {
    tab.searchText = e.target.value;
    mountCommitList(tab);
  });
  document.getElementById('filter-author')?.addEventListener('input', (e) => {
    tab.authorFilter = e.target.value;
    mountCommitList(tab);
  });

  mountCommitList(tab);
  renderLogInspectorContent(tab);
}

function renderLocalView(container, tab) {
  const snap = tab.snapshot;
  const staged = snap.local_changes.filter((c) => c.staged);
  const unstaged = snap.local_changes.filter((c) => c.unstaged);

  container.innerHTML = `
    <div class="pane" id="pane-local-left" style="width:${state.layout.localLeftW}px;flex-shrink:0;background:var(--bg-panel)">
      <div class="section-hdr">
        <span>Local Changes (${snap.local_changes.length})</span>
        <div class="toolbar-group">
          <button class="btn sm" id="btn-stage-all">Stage All</button>
          <button class="btn sm" id="btn-unstage-all">Unstage All</button>
        </div>
      </div>
      <div class="scroll-y">
        <div class="ref-group-title">Staged (${staged.length})</div>
        ${staged.map((c) => {
          const [b, cls] = statusBadge(c.status);
          return `<div class="file-row" data-local-path="${esc(c.path)}" data-staged="1" data-untracked="0">
            <div class="file-left">
              <button class="btn sm" data-unstage="${esc(c.path)}">−</button>
              <span class="${cls}" style="font-family:var(--font-mono);font-weight:700">${b}</span>
              <span class="file-path ${cls}">${esc(c.path)}</span>
            </div>
          </div>`;
        }).join('') || `<div style="padding:4px 10px;color:var(--fg-muted)">No staged files</div>`}
        <div class="ref-group-title">Unstaged (${unstaged.length})</div>
        ${unstaged.map((c) => {
          const [b, cls] = statusBadge(c.status);
          const unt = c.status === 'Untracked' ? '1' : '0';
          return `<div class="file-row" data-local-path="${esc(c.path)}" data-staged="0" data-untracked="${unt}">
            <div class="file-left">
              <button class="btn sm" data-stage="${esc(c.path)}">+</button>
              <span class="${cls}" style="font-family:var(--font-mono);font-weight:700">${b}</span>
              <span class="file-path ${cls}">${esc(c.path)}</span>
            </div>
          </div>`;
        }).join('') || `<div style="padding:4px 10px;color:var(--fg-muted)">Working tree clean</div>`}
      </div>
      <div style="padding:8px;border-top:1px solid var(--border);background:var(--bg-alt);display:flex;flex-direction:column;gap:6px">
        <textarea id="local-commit-msg" rows="3" placeholder="Commit message...">${esc(tab.commitMsg)}</textarea>
        <div style="display:flex;justify-content:space-between;align-items:center">
          <label style="display:flex;align-items:center;gap:4px;font-size:11px"><input type="checkbox" id="local-amend" ${tab.amend ? 'checked' : ''} /> Amend</label>
          <button class="btn primary sm" id="btn-do-commit">Commit</button>
        </div>
      </div>
    </div>
    <div class="splitter-v" id="split-local"></div>
    <div class="pane" id="local-diff-host" style="flex:1;background:var(--bg-win)"></div>`;

  const pLeft = document.getElementById('pane-local-left');
  const diffHost = document.getElementById('local-diff-host');

  const paintDiff = () => {
    const attachBtn = state.canAttachContext && tab.diff
      ? `<button class="btn sm" data-attach-diff="1">📎 Attach Diff</button>`
      : '';
    mountDiffViewer(
      diffHost,
      tab.diff,
      tab.diffMode,
      attachBtn,
      (m) => { tab.diffMode = m; paintDiff(); },
      () => {
        if (!tab.diff) return;
        const txt = tab.diff.lines.slice(0, 400).map((l) => `${l.kind === 'Added' ? '+' : l.kind === 'Deleted' ? '-' : ' '}${l.text}`).join('\n');
        attachTextToChat(`Local Diff: ${tab.diff.file_path.split('/').pop()}`, tab.diff.file_path, `File: ${tab.diff.file_path}\n\n\`\`\`diff\n${txt}\n\`\`\``);
      }
    );
  };
  paintDiff();

  attachSplitter(document.getElementById('split-local'), 'x', (dx) => {
    state.layout.localLeftW = Math.max(200, Math.min(600, state.layout.localLeftW + dx));
    pLeft.style.width = `${state.layout.localLeftW}px`;
  });
  document.getElementById('btn-stage-all')?.addEventListener('click', () => runAction(tab, 'stage_all'));
  document.getElementById('btn-unstage-all')?.addEventListener('click', () => runAction(tab, 'unstage_all'));
  container.querySelectorAll('[data-stage]').forEach((b) =>
    b.addEventListener('click', (e) => { e.stopPropagation(); runAction(tab, 'stage_file', { target: b.dataset.stage }); })
  );
  container.querySelectorAll('[data-unstage]').forEach((b) =>
    b.addEventListener('click', (e) => { e.stopPropagation(); runAction(tab, 'unstage_file', { target: b.dataset.unstage }); })
  );
  container.querySelectorAll('[data-local-path]').forEach((row) => {
    row.addEventListener('click', async () => {
      try {
        const data = await callTool('lwgit_local_file_diff', {
          repo_path: snap.repo_path,
          file_path: row.dataset.localPath,
          staged: row.dataset.staged === '1',
          untracked: row.dataset.untracked === '1',
        });
        tab.diff = data.diff;
        paintDiff();
      } catch (err) {
        setStatus(err.message, true);
      }
    });
  });
  document.getElementById('local-commit-msg')?.addEventListener('input', (e) => { tab.commitMsg = e.target.value; });
  document.getElementById('local-amend')?.addEventListener('change', (e) => { tab.amend = e.target.checked; });
  document.getElementById('btn-do-commit')?.addEventListener('click', () => {
    if (!tab.commitMsg.trim()) return setStatus('Commit message is empty', true);
    runAction(tab, 'commit', { message: tab.commitMsg, amend: tab.amend });
  });
}

function renderBranchStatsView(container, tab) {
  const snap = tab.snapshot;
  const branches = (snap.refs || []).filter((r) => r.kind === 'LocalBranch' || r.kind === 'RemoteBranch').map((r) => r.name);
  const st = tab.branchStats;

  container.innerHTML = `
    <div class="pane" style="flex:1">
      <div class="filter-bar">
        <span>Target:</span>
        <select id="bs-target">${branches.map((b) => `<option value="${esc(b)}" ${b === tab.branchTarget ? 'selected' : ''}>${esc(b)}</option>`).join('')}</select>
        <span>Base:</span>
        <select id="bs-base"><option value="">(Full Branch)</option>${branches.map((b) => `<option value="${esc(b)}" ${b === tab.branchBase ? 'selected' : ''}>${esc(b)}</option>`).join('')}</select>
        <button class="btn primary sm" id="bs-run">Analyze</button>
        ${st ? `<span style="margin-left:auto;font-family:var(--font-mono)">${st.commit_count} commits • ${st.files.length} files • <span class="st-A">+${st.total_additions}</span> <span class="st-U">-${st.total_deletions}</span></span>` : ''}
      </div>
      <div style="flex:1;min-height:0;display:flex">
        <div class="pane" id="pane-bs-left" style="width:${state.layout.branchStatsLeftW}px;flex-shrink:0;background:var(--bg-panel)">
          <div class="scroll-y" id="bs-files-scroll"></div>
        </div>
        <div class="splitter-v" id="split-bs"></div>
        <div class="pane" id="bs-diff-host" style="flex:1;background:var(--bg-win)"></div>
      </div>
    </div>`;

  const pLeft = document.getElementById('pane-bs-left');
  const diffHost = document.getElementById('bs-diff-host');
  const filesScroll = document.getElementById('bs-files-scroll');

  const paintDiff = () => {
    mountDiffViewer(diffHost, tab.diff, tab.diffMode, '', (m) => { tab.diffMode = m; paintDiff(); });
  };
  paintDiff();

  if (st && filesScroll) {
    mountVirtualList(
      filesScroll,
      st.files.length,
      22,
      (i) => {
        const f = st.files[i];
        const [b, cls] = statusBadge(f.status);
        return `<div class="file-row ${f.path === tab.branchSelectedFile ? 'selected' : ''}" style="height:22px" data-bs-file="${esc(f.path)}">
          <div class="file-left"><span class="${cls}" style="font-family:var(--font-mono);font-weight:700">${b}</span><span class="file-path ${cls}">${esc(f.path)}</span></div>
          <div class="file-stats">${f.additions ? `<span class="st-A">+${f.additions}</span>` : ''}${f.deletions ? `<span class="st-U">-${f.deletions}</span>` : ''}</div>
        </div>`;
      },
      async (e) => {
        const row = e.target.closest('[data-bs-file]');
        if (!row) return;
        tab.branchSelectedFile = row.dataset.bsFile;
        try {
          const data = await callTool('lwgit_branch_file_diff', {
            repo_path: snap.repo_path,
            target_branch: tab.branchTarget,
            base_branch: tab.branchBase || '',
            file_path: tab.branchSelectedFile,
          });
          tab.diff = data.diff;
          paintDiff();
        } catch (err) {
          setStatus(err.message, true);
        }
      }
    );
  } else if (filesScroll) {
    filesScroll.innerHTML = `<div class="empty-state">Choose branches and click Analyze</div>`;
  }

  attachSplitter(document.getElementById('split-bs'), 'x', (dx) => {
    state.layout.branchStatsLeftW = Math.max(180, Math.min(600, state.layout.branchStatsLeftW + dx));
    pLeft.style.width = `${state.layout.branchStatsLeftW}px`;
  });
  document.getElementById('bs-target')?.addEventListener('change', (e) => { tab.branchTarget = e.target.value; });
  document.getElementById('bs-base')?.addEventListener('change', (e) => { tab.branchBase = e.target.value; });
  document.getElementById('bs-run')?.addEventListener('click', async () => {
    setStatus(`Analyzing branch ${tab.branchTarget}...`);
    try {
      const data = await callTool('lwgit_branch_stats', {
        repo_path: snap.repo_path,
        target_branch: tab.branchTarget,
        base_branch: tab.branchBase || '',
      });
      tab.branchStats = data.stats;
      tab.diff = null;
      setStatus(`Branch ${tab.branchTarget}: ${data.stats.commit_count} commits, ${data.stats.files.length} files`);
      renderMain();
    } catch (err) {
      setStatus(err.message, true);
    }
  });
}

function renderMain() {
  const el = document.getElementById('main-area');
  const tab = activeTab();
  if (!tab) {
    el.innerHTML = `<div class="empty-state">
      <div style="font-size:20px;font-weight:700;color:var(--accent)">LWGit</div>
      <div>Open a Git repository to inspect its DAG log, diffs, local changes, and branch stats.</div>
      <button class="btn primary" id="welcome-open">📂 Open Repository...</button>
    </div>`;
    document.getElementById('welcome-open')?.addEventListener('click', showOpenModal);
    return;
  }
  if (!tab.snapshot) {
    el.innerHTML = `<div class="empty-state">${tab.loading ? 'Loading repository...' : 'Failed to load repository.'}</div>`;
    return;
  }
  if (tab.view === 'local') renderLocalView(el, tab);
  else if (tab.view === 'branch_stats') renderBranchStatsView(el, tab);
  else renderLogView(el, tab);
}

function renderAll() {
  renderTabsBar();
  renderToolbar();
  renderMain();
}

function showOpenModal() {
  const modal = document.getElementById('open-modal');
  const input = document.getElementById('modal-path-input');
  const recentEl = document.getElementById('modal-recent-list');
  input.value = '';
  recentEl.innerHTML = state.recentRepos.length
    ? `<div style="font-size:11px;color:var(--fg-secondary);margin-top:4px">Recent Repositories</div>` +
      state.recentRepos.map((p) => `<div class="modal-recent-item" data-recent="${esc(p)}">${esc(p)}</div>`).join('')
    : '';
  recentEl.querySelectorAll('[data-recent]').forEach((item) => {
    item.addEventListener('click', () => {
      modal.classList.add('hidden');
      openRepoTab(item.dataset.recent);
    });
  });
  modal.classList.remove('hidden');
  input.focus();
}

document.getElementById('modal-cancel-btn')?.addEventListener('click', () => {
  document.getElementById('open-modal').classList.add('hidden');
});
document.getElementById('modal-open-btn')?.addEventListener('click', () => {
  const val = document.getElementById('modal-path-input').value.trim();
  if (!val) return;
  document.getElementById('open-modal').classList.add('hidden');
  openRepoTab(val);
});
document.getElementById('modal-path-input')?.addEventListener('keydown', (e) => {
  if (e.key === 'Enter') document.getElementById('modal-open-btn').click();
  if (e.key === 'Escape') document.getElementById('modal-cancel-btn').click();
});

async function initFromPayload(payload) {
  if (!payload) return;
  state.hasDesktopExe = !!payload.hasDesktopExe;
  state.recentRepos = payload.recentRepos || [];
  const openRepos = payload.openRepos || [];
  const requested = payload.requestedRepo;

  if (state.tabs.length === 0) {
    for (const p of openRepos) {
      await openRepoTab(p, false);
    }
    if (state.tabs.length > 0) {
      state.activeTabIdx = Math.min(payload.activeRepoIndex || 0, state.tabs.length - 1);
    }
  }
  if (requested) {
    await openRepoTab(requested, true);
  } else if (state.tabs.length === 0 && state.recentRepos.length > 0) {
    await openRepoTab(state.recentRepos[0], true);
  } else {
    renderAll();
  }
}

app.ontoolinput = ({ arguments: args }) => {
  if (args?.repo_path) setStatus(`Opening ${args.repo_path}...`);
};

app.ontoolresult = (result) => {
  if (result?.structuredContent) {
    initFromPayload(result.structuredContent);
  }
};

app.onhostcontextchanged = (ctx) => {
  if (ctx?.theme) applyDocumentTheme(ctx.theme);
  if (ctx?.styles?.variables) applyHostStyleVariables(ctx.styles.variables);
};

async function boot() {
  try {
    await app.connect();
    state.connected = true;
    const ctx = app.getHostContext();
    if (ctx?.theme) applyDocumentTheme(ctx.theme);
    if (ctx?.styles?.variables) applyHostStyleVariables(ctx.styles.variables);
    const caps = app.getHostCapabilities();
    state.canAttachContext = !!caps?.updateModelContext;
    setStatus('Ready');

    setTimeout(async () => {
      if (state.tabs.length === 0) {
        try {
          const cfg = await callTool('lwgit_get_config');
          await initFromPayload(cfg);
        } catch {}
      }
    }, 250);
  } catch (err) {
    setStatus(`Connect error: ${err.message}`, true);
  }
}

boot();
