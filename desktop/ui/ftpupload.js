// OpenFTPUpload UI: servers and upload profiles, the compared plan with its selection, the upload
// and its history. No framework, no build step. What may be uploaded or deleted is decided and
// enforced by the core; this page only shows it and passes the selection on.
import {
  invoke, listen, h, icon, button, iconButton, menuButton, openDialog, confirmDialog, row, banner,
  updateBanner, renderToast, refresher, call, formatTime,
} from './common.js';

const PHASES = {
  scan: 'Lokale Dateien lesen', listServer: 'Ordner auf dem Server lesen', compare: 'Mit dem Server vergleichen', upload: 'Dateien hochladen',
  delete: 'Dateien löschen', checkSizes: 'Größen auf dem Server prüfen', checkHttp: 'Öffentliche Seite prüfen',
};
const CATEGORIES = {
  new: ['Neu', 'green'], changed: ['Geändert', 'accent'], remove: ['Wird entfernt', 'red'], blocked: ['Geschützt', 'orange'],
  unchanged: ['Unverändert', ''], remoteOnly: ['Nur auf dem Server', ''],
};
const CHANGES = ['new', 'changed', 'remove', 'blocked'];
const FILTERS = [
  ['changes', 'Alle Änderungen'],
  ...['new', 'changed', 'remove', 'blocked', 'unchanged', 'remoteOnly'].map((id) => [id, CATEGORIES[id][0]]),
];

let view = null;
let profileId = null;
let tab = 'preview';
let lastPhase = 'idle';
let hostKeyOpen = false;

// The compared plan and what the user chose from it; kept while its id stays the same.
let plan = null;
let tree = null;
let planLoading = null;
let picked = new Set();
let openFolders = new Set();
let filter = 'changes';

let history = { key: null, profileId: null, entries: [], error: null };
// The elements `progress` events update, while an operation of the shown profile runs.
let progressParts = null;

const refresh = refresher(setView);

// MARK: Helpers

function bytes(n) {
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let value = n;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value.toLocaleString('de-DE', { maximumFractionDigits: unit ? 1 : 0 })} ${units[unit]}`;
}

const files = (n) => (n === 1 ? '1 Datei' : `${n} Dateien`);
const account = (s) => `${s.user}@${s.host}:${s.port}`;
const currentProfile = () => view.config.profiles.find((p) => p.id === profileId) ?? null;
const serverOf = (profile) => view.config.servers.find((s) => s.id === profile?.serverId) ?? null;
const idle = () => view.phase === 'idle' && !view.configError;

// Stable element ids for paths, so the focus survives re-rendering.
const ids = new Map();
const idFor = (key) => {
  if (!ids.has(key)) ids.set(key, `up-${ids.size}`);
  return ids.get(key);
};

// MARK: View

function setView(next) {
  const started = next.phase !== 'idle' && lastPhase === 'idle';
  view = next;
  lastPhase = view.phase;
  const exists = (id) => view.config.profiles.some((p) => p.id === id);
  if (started && exists(view.activeProfileId)) {
    profileId = view.activeProfileId;
    tab = 'preview';
  }
  if (!exists(profileId)) {
    profileId = [view.activeProfileId, view.plan?.profileId, view.config.profiles[0]?.id].find(exists) ?? null;
  }
  const root = document.documentElement;
  root.classList.toggle('vibrancy', !!view.vibrancy);
  root.classList.toggle('mac', view.platform === 'macos');
  if (view.plan?.id !== plan?.id) {
    plan = null;
    tree = null;
    if (view.plan) loadPlan(view.plan.id);
  }
  loadHistory();
  render();
  renderToast(view);
  if (view.pendingHostKey && !hostKeyOpen) hostKeyDialog();
}

async function loadPlan(id) {
  if (planLoading === id) return;
  planLoading = id;
  try {
    const loaded = await invoke('get_plan');
    if (loaded && loaded.id === view.plan?.id) {
      plan = loaded;
      picked = new Set(loaded.entries.filter((e) => e.selectable && e.preselected).map((e) => e.path));
      filter = 'changes';
      tree = buildTree(loaded.entries);
      openFolders = initiallyOpen(loaded.entries);
      render();
    }
  } finally {
    planLoading = null;
  }
}

/** Fetches the history again when the profile or its last run changed. */
async function loadHistory() {
  const run = view.lastRun?.profileId === profileId ? view.lastRun.entry : null;
  const key = JSON.stringify([profileId, run?.runId, run?.finishedAt, !!run?.check]);
  if (key === history.key) return;
  const id = profileId;
  history = { key, profileId: id, entries: history.profileId === id ? history.entries : [], error: null };
  if (!id) return;
  let entries = [];
  let error = null;
  try {
    entries = await invoke('get_history', { profileId: id });
  } catch (e) {
    error = String(e);
  }
  if (history.key !== key) return;
  history = { key, profileId: id, entries, error };
  render();
}

// MARK: Render

function render() {
  renderSidebar();
  renderBanners();
  renderMain();
}

let sidebarSignature = '';

function renderSidebar() {
  const signature = JSON.stringify([view.config.profiles.map((p) => [p.id, p.name]), profileId, view.phase, view.activeProfileId,
    view.version, view.devBuild, view.checkingUpdate, view.config.noUpdateCheck, !!view.configError]);
  if (signature === sidebarSignature) return;
  sidebarSignature = signature;
  const focused = document.activeElement?.id;
  const sidebar = document.getElementById('sidebar');
  const check = (beta) => () => call('check_for_updates', { beta });
  sidebar.replaceChildren(
    h('div', { class: 'brand', 'data-tauri-drag-region': '' }, h('img', { class: 'logo', src: 'upload-icon.svg', alt: '' }), 'OpenFTPUpload'),
    ...view.config.profiles.map((p) => h('button', {
      type: 'button', id: idFor(`nav:${p.id}`), title: p.name, class: `nav-item up-sidebar-item ${p.id === profileId ? 'active' : ''}`,
      'aria-current': p.id === profileId ? 'page' : null,
      onclick: () => selectProfile(p.id),
    }, icon('upload'), h('span', null, p.name),
      view.phase !== 'idle' && view.activeProfileId === p.id && h('span', { class: 'nav-badge', title: 'Ein Vorgang läuft' }, '…'))),
    h('button', { type: 'button', id: 'nav-new', class: 'nav-item', disabled: !idle(), onclick: () => profileDialog(null) },
      icon('plus'), h('span', null, 'Neues Profil …')),
    h('div', { class: 'sidebar-footer' },
      h('button', { type: 'button', id: 'nav-servers', class: 'nav-item', disabled: !idle(), onclick: serversDialog },
        icon('globe'), h('span', null, 'Server …')),
      h('div', { class: 'version' },
        view.devBuild ? 'OpenFTPUpload Entwicklungsversion' : `OpenFTPUpload ${view.version}`,
        view.checkingUpdate ? h('span', null, 'Suche nach Updates …') : [
          button('Nach Updates suchen', check(false), { cls: 'link', id: 'nav-check' }),
          button('Nach Beta-Version suchen', check(true), { cls: 'link', id: 'nav-beta', title: 'Beta-Versionen sind zum Testen gedacht' }),
        ],
        h('label', { class: 'check-line' },
          h('input', { type: 'checkbox', id: 'nav-auto', checked: !view.config.noUpdateCheck, disabled: !idle(),
            onchange: (e) => call('set_update_check', { enabled: e.target.checked }) }),
          'Beim Start nach neuen Versionen suchen'))),
  );
  if (focused) sidebar.querySelector(`#${CSS.escape(focused)}`)?.focus({ preventScroll: true });
}

function selectProfile(id) {
  if (profileId === id) return;
  profileId = id;
  loadHistory();
  render();
}

function renderBanners() {
  const items = [];
  if (view.availableUpdate) items.push(updateBanner(view, 'OpenFTPUpload'));
  if (view.configError) items.push(banner('error', view.configError));
  if (view.error) items.push(banner('error', view.error, [['Schließen', () => call('dismiss')]]));
  const profile = currentProfile();
  if (profile && !profile.sourceDir) {
    items.push(banner('warning', 'Wähle zuerst den Quellordner.', [['Profil bearbeiten', () => profileDialog(profile), { disabled: !idle() }]]));
  }
  document.getElementById('banners').replaceChildren(...items);
}

function renderMain() {
  const main = document.getElementById('main');
  const focused = main.contains(document.activeElement) ? document.activeElement.id : null;
  const scroll = main.scrollTop;
  progressParts = null;
  const profile = currentProfile();
  if (!profile) main.replaceChildren(welcome());
  else main.replaceChildren(pageHeader(profile), tabs(), h('div', { class: 'up-stack', id: 'up-panel', role: 'tabpanel', 'aria-labelledby': `tab-${tab}` },
    tab === 'preview' ? preview(profile) : historyList()));
  main.scrollTop = scroll;
  if (focused) main.querySelector(`#${CSS.escape(focused)}`)?.focus({ preventScroll: true });
}

function welcome() {
  const hasServer = view.config.servers.length > 0;
  return h('div', { class: 'empty' },
    h('img', { src: 'upload-icon.svg', alt: '' }),
    h('h2', null, 'Willkommen'),
    h('p', { class: 'muted' }, 'OpenFTPUpload lädt fertige Ordner per SFTP auf deine Webserver. Die App baut und ändert nichts an deinen Dateien.'),
    h('div', { class: 'line' }, button(hasServer ? 'Profil anlegen …' : 'Server anlegen …',
      () => (hasServer ? profileDialog(null) : serverDialog(null)), { cls: 'primary', iconName: 'plus', disabled: !idle() })));
}

function pageHeader(profile) {
  const server = serverOf(profile);
  const drag = { 'data-tauri-drag-region': '' };
  const subtitle = `${profile.sourceDir || 'Kein Quellordner'} → ${server ? account(server) : 'Server fehlt'} ${profile.remoteDir}`;
  return h('header', { class: 'page-header', ...drag },
    h('div', { class: 'page-title', ...drag },
      h('div', { class: 'page-title-line', ...drag }, h('h1', { class: 'ellipsis', ...drag }, profile.name)),
      h('p', { class: 'selectable', ...drag }, subtitle)),
    h('div', { class: 'page-actions' },
      menuButton('Weitere Aktionen', () => [
        ['Profil bearbeiten …', () => profileDialog(profile), { iconName: 'gear', disabled: !idle() }],
        ['Server bearbeiten …', () => serverDialog(server), { iconName: 'globe', disabled: !idle() || !server }],
        ['Öffentliche Seite öffnen', () => call('open_url', { url: profile.publicUrl }), { iconName: 'external', disabled: !profile.publicUrl }],
        '-',
        ['Profil löschen …', () => deleteProfile(profile), { iconName: 'trash', danger: true, disabled: !idle() }],
      ], { id: 'up-more' }),
      button('Alles löschen und neu hochladen …', () => call('plan_replace', { profileId: profile.id }), {
        id: 'up-replace', cls: 'danger', iconName: 'trash', disabled: !idle() || !profile.sourceDir,
        title: 'Zeigt zuerst, was auf dem Server gelöscht würde; ändert dort noch nichts',
      }),
      button('Vergleichen', () => call('compare', { profileId: profile.id }), {
        id: 'up-compare', cls: 'primary', iconName: 'refresh', disabled: !idle() || !profile.sourceDir,
        title: 'Vergleicht den Quellordner mit dem Server; ändert dort nichts',
      })));
}

function tabs() {
  const entry = (id, label) => h('button', {
    type: 'button', class: 'tab', role: 'tab', id: `tab-${id}`, 'aria-selected': String(tab === id), 'aria-controls': 'up-panel',
    tabindex: tab === id ? '0' : '-1', onclick: () => showTab(id),
  }, label);
  return h('div', {
    class: 'tabs', role: 'tablist', 'aria-label': 'Ansicht',
    onkeydown: (e) => {
      if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(e.key)) return;
      e.preventDefault();
      const next = e.key === 'Home' ? 'preview' : e.key === 'End' ? 'history' : tab === 'preview' ? 'history' : 'preview';
      showTab(next);
      document.getElementById(`tab-${next}`)?.focus();
    },
  }, entry('preview', 'Vorschau'), entry('history', 'Verlauf'));
}

function showTab(next) {
  if (tab === next) return;
  tab = next;
  renderMain();
}

// MARK: Preview

function preview(profile) {
  if (view.phase !== 'idle' && view.activeProfileId === profile.id) return [progressBlock(), view.phase === 'verifying' && lastRunCard()];
  if (view.plan?.profileId === profile.id) {
    return plan ? planView() : h('div', { class: 'note' }, 'Der Vergleich wird geladen …');
  }
  return [lastRunCard(), h('div', { class: 'note' }, 'Noch nicht verglichen. „Vergleichen“ ändert nichts auf dem Server.')];
}

function progressBlock() {
  const title = { comparing: 'Wird verglichen …', executing: 'Wird hochgeladen …', verifying: 'Wird geprüft …' }[view.phase];
  progressParts = {
    step: h('div', { class: 'muted small', role: 'status' }),
    bar: h('progress', { 'aria-label': title }),
    path: h('div', { class: 'up-path mono muted ellipsis' }),
  };
  showProgress(view.progress);
  return h('section', { class: 'panel up-progress' },
    h('strong', null, title), progressParts.step, progressParts.bar, progressParts.path,
    button('Abbrechen', () => call('cancel'), { id: 'up-cancel', iconName: 'stop', cls: 'danger' }));
}

function showProgress(progress) {
  if (!progressParts) return;
  const { step, bar, path } = progressParts;
  const total = progress?.total ?? 0;
  step.textContent = !progress ? 'Wird vorbereitet …'
    : `${PHASES[progress.phase] ?? progress.phase}${total ? `: ${progress.done} von ${total}` : ''}`;
  if (total) {
    bar.max = total;
    bar.value = progress.done;
  } else {
    bar.removeAttribute('value');
  }
  path.textContent = progress?.path ?? '';
  path.title = path.textContent;
}

// MARK: Plan

/** Folders and files apart: a path can be both, e.g. a former file that is a folder now. */
function buildTree(entries) {
  const folder = (path) => ({ path, folders: new Map(), files: [] });
  const root = folder('');
  for (const entry of entries) {
    const isDir = entry.path.endsWith('/');
    const parts = (isDir ? entry.path.slice(0, -1) : entry.path).split('/');
    const name = parts.pop() + (isDir ? '/' : '');
    let node = root;
    for (const part of parts) {
      if (!node.folders.has(part)) node.folders.set(part, folder(node.path ? `${node.path}/${part}` : part));
      node = node.folders.get(part);
    }
    node.files.push({ name, entry });
  }
  return root;
}

/** With few changes every folder that holds one is open from the start. */
function initiallyOpen(entries) {
  const changed = entries.filter((e) => CHANGES.includes(e.category));
  const open = new Set();
  if (changed.length > 200) return open;
  for (const { path } of changed) {
    const parts = path.split('/');
    for (let i = 1; i < parts.length; i += 1) open.add(parts.slice(0, i).join('/'));
  }
  return open;
}

const inFilter = (entry) => (filter === 'changes' ? CHANGES.includes(entry.category) : entry.category === filter);

/** The files of a folder and below that the current filter shows. */
function shown(node) {
  const own = node.files.map((f) => f.entry).filter(inFilter);
  return own.concat(...[...node.folders.values()].map(shown));
}

function setPicked(entries, on) {
  for (const entry of entries) {
    if (!entry.selectable) continue;
    if (on) picked.add(entry.path);
    else picked.delete(entry.path);
  }
  renderMain();
}

function treeRows(node, depth) {
  const indent = () => Array.from({ length: depth }, () => h('span', { class: 'up-indent' }));
  const rows = [];
  const folders = [...node.folders].sort(([a], [b]) => a.localeCompare(b, 'de'));
  for (const [name, child] of folders) {
    const below = shown(child);
    if (!below.length) continue;
    const selectable = below.filter((e) => e.selectable);
    const chosen = selectable.filter((e) => picked.has(e.path)).length;
    // The folder ticks only what is ticked by default; anything edited on the server is ticked by hand.
    const wanted = selectable.filter((e) => e.preselected);
    const all = wanted.length > 0 && wanted.every((e) => picked.has(e.path));
    const open = openFolders.has(child.path);
    const checkbox = plan.replace || filter === 'unchanged' || filter === 'remoteOnly' ? h('span', { class: 'up-slot' }) : h('input', {
      type: 'checkbox', id: idFor(`dir-check:${child.path}`), 'aria-label': `Ordner ${child.path} auswählen`,
      checked: all, indeterminate: !all && chosen > 0, disabled: !wanted.length && !chosen,
      onchange: (e) => (e.target.checked && wanted.length ? setPicked(wanted, true) : setPicked(selectable, false)),
    });
    rows.push(h('div', { class: 'up-line' }, indent(),
      h('button', {
        type: 'button', class: 'up-toggle', id: idFor(`dir:${child.path}`), 'aria-expanded': String(open),
        'aria-label': `Ordner ${child.path} ${open ? 'zuklappen' : 'aufklappen'}`,
        onclick: () => {
          if (open) openFolders.delete(child.path);
          else openFolders.add(child.path);
          renderMain();
        },
      }),
      checkbox,
      h('strong', { class: 'up-name ellipsis', title: child.path }, `${name}/`),
      h('span', { class: 'muted small' }, files(below.length)),
      h('span', { class: 'up-size' }, bytes(below.reduce((sum, e) => sum + e.size, 0)))));
    if (open) rows.push(...treeRows(child, depth + 1));
  }
  for (const { name, entry } of [...node.files].sort((a, b) => a.name.localeCompare(b.name, 'de'))) {
    if (!inFilter(entry)) continue;
    const [label, tone] = CATEGORIES[entry.category];
    const checkbox = plan.replace || entry.category === 'unchanged' || entry.category === 'remoteOnly' ? h('span', { class: 'up-slot' }) : h('input', {
      type: 'checkbox', id: idFor(`file:${entry.path}`), 'aria-label': `${entry.path} auswählen`,
      checked: picked.has(entry.path), disabled: !entry.selectable, onchange: (e) => setPicked([entry], e.target.checked),
    });
    rows.push(h('div', { class: 'up-line' }, indent(), h('span', { class: 'up-indent' }), checkbox,
      h('span', { class: 'up-name ellipsis selectable', title: entry.path }, name),
      h('span', { class: `badge ${tone}` }, label),
      entry.foreign && h('span', { class: 'badge orange' }, entry.category === 'remove' ? 'nicht von dieser App' : 'überschreibt fremde Datei'),
      entry.reason && h('span', { class: 'up-reason muted small ellipsis', title: entry.reason }, entry.reason),
      h('span', { class: 'up-size' }, name.endsWith('/') ? '' : bytes(entry.size))));
  }
  return rows;
}

/** Files that often exist only on the server, such as settings with passwords. */
const PRECIOUS = /(^|\/)([^/]*config[^/]*\.php|\.env[^/]*|\.ht[^/]*|[^/]*\.(sql|sqlite|db))$/i;

/** What replacing the whole folder would do. */
function replacement() {
  const of = (...wanted) => plan.entries.filter((e) => wanted.includes(e.category));
  const uploads = of('new', 'changed');
  const removes = of('remove');
  return {
    uploads: uploads.length,
    size: uploads.reduce((sum, e) => sum + e.size, 0),
    removes: removes.length,
    foreign: removes.filter((e) => e.foreign).length,
    precious: removes.filter((e) => PRECIOUS.test(e.path)).map((e) => e.path),
    kept: plan.entries.filter((e) => e.category === 'blocked' && e.blockedAction === 'delete').map((e) => e.path),
  };
}

const someOf = (paths) => paths.slice(0, 8).join(', ') + (paths.length > 8 ? ` und ${paths.length - 8} weitere` : '');

function replaceSummary(r) {
  return [
    h('div', null, `${files(r.uploads)} (${bytes(r.size)}) ${r.uploads === 1 ? 'wird' : 'werden'} neu hochgeladen, auch unveränderte. Danach ${r.removes === 1 ? 'wird' : 'werden'} ${files(r.removes)}`
      + `${plan.replace.folderCount ? ` und ${plan.replace.folderCount} Ordner` : ''} auf dem Server gelöscht.`),
    r.foreign > 0 && h('div', null, `${r.foreign} davon ${r.foreign === 1 ? 'stammt' : 'stammen'} nicht von dieser App.`),
    r.precious.length > 0 && h('div', null, h('strong', null, 'Gibt es vielleicht nur auf dem Server: '), someOf(r.precious)),
    r.kept.length > 0 && h('div', null, h('strong', null, 'Bleibt: '), someOf(r.kept)),
  ];
}

/** Everything goes, so the name of the folder has to be typed. */
function confirmReplace() {
  const { id, target, replace } = plan;
  const r = replacement();
  const state = { typed: '' };
  const { dialog } = openDialog('Alles löschen und neu hochladen?', (close) => {
    const go = button('Löschen und hochladen', async () => {
      close();
      await call('replace', { planId: id, confirmation: state.typed });
    }, { id: 'replace-go', cls: 'primary danger-fill', disabled: state.typed.trim() !== replace.confirm });
    return {
      body: [
        h('h2', null, 'Alles löschen und neu hochladen?'),
        h('div', { class: 'selectable up-replace-text' },
          h('div', null, h('strong', null, 'Ziel: '), `${account(target)}, Ordner ${target.remoteDir}`), replaceSummary(r),
          h('div', null, 'Gelöschtes lässt sich nicht wiederherstellen.')),
        row(`Zur Bestätigung „${replace.confirm}“ eingeben`, h('input', {
          type: 'text', value: state.typed, spellcheck: 'false', autocomplete: 'off', autocapitalize: 'off',
          oninput: (e) => {
            state.typed = e.target.value;
            go.disabled = state.typed.trim() !== replace.confirm;
          },
        }), 'replace-name'),
      ],
      actions: [button('Abbrechen', close, { id: 'replace-cancel' }), go],
    };
  });
  dialog.querySelector('#replace-name')?.focus();
}

/** What the selection would do. */
function selection() {
  const chosen = plan.entries.filter((e) => picked.has(e.path));
  const uploads = chosen.filter((e) => e.category !== 'remove');
  return {
    paths: chosen.map((e) => e.path),
    uploads: uploads.length,
    size: uploads.reduce((sum, e) => sum + e.size, 0),
    removes: chosen.length - uploads.length,
    foreign: uploads.filter((e) => e.foreign).length,
    // Not ticked by default and not foreign: edited on the server since the last upload.
    edited: chosen.filter((e) => !e.preselected).length,
  };
}

function planView() {
  const { counts, target } = plan;
  const changes = counts.new + counts.changed + counts.remove + counts.blocked;
  const chosen = selection();
  const rows = treeRows(tree, 0);
  const skipped = plan.skippedLocal;
  return [
    h('div', { class: 'facts selectable' },
      h('span', null, h('strong', null, 'Ziel: '), `${account(target)} · ${target.remoteDir}`),
      h('span', null, h('strong', null, 'Neu und geändert: '), `${files(counts.new + counts.changed)}, ${bytes(plan.uploadBytes)}`),
      h('span', null, h('strong', null, 'Verglichen: '), formatTime(plan.createdAt))),
    plan.replace && h('div', { class: 'note-box error up-replace-text selectable' },
      h('strong', null, `Alles löschen und neu hochladen: ${target.remoteDir}`), replaceSummary(replacement()),
      h('div', null, 'Noch ist nichts passiert. Was bleiben soll, gehört im Profil in die Schutzliste.')),
    changes === 0 && h('div', { class: 'note-box ok' }, 'Alles ist aktuell.'),
    h('div', { class: 'segmented up-filters', role: 'group', 'aria-label': 'Filter' }, FILTERS.map(([id, label]) => h('button', {
      type: 'button', id: `up-filter-${id}`, class: `segment ${filter === id ? 'on' : ''}`, 'aria-pressed': String(filter === id),
      onclick: () => { filter = id; renderMain(); },
    }, label, h('span', { class: 'segment-count' }, id === 'changes' ? changes : counts[id])))),
    rows.length ? h('div', { class: 'up-tree' }, rows) : h('div', { class: 'note' }, 'Keine Dateien in dieser Ansicht.'),
    skipped.length > 0 && h('details', { class: 'fold' },
      h('summary', null, `Nicht berücksichtigt: ${skipped.length}`),
      h('ul', { class: 'up-problems selectable' }, skipped.slice(0, 50).map((s) => h('li', null, `${s.path}: ${s.reason}`)),
        skipped.length > 50 && h('li', null, `… ${skipped.length - 50} weitere`))),
    h('div', { class: 'up-footer' },
      !plan.replace && h('span', { role: 'status' }, `${chosen.paths.length} ausgewählt · ${bytes(chosen.size)}`),
      h('span', { class: 'spacer' }),
      button('Verwerfen', () => call('discard_plan'), { id: 'up-discard' }),
      plan.replace ? button('Löschen und hochladen …', confirmReplace, { id: 'up-replace-start', cls: 'primary danger-fill', iconName: 'trash', disabled: !idle() })
        : button('Hochladen …', confirmUpload, { id: 'up-upload', cls: 'primary', iconName: 'upload', disabled: !chosen.paths.length || !idle() })),
  ];
}

function confirmUpload() {
  const { id, target } = plan;
  const chosen = selection();
  const where = `${account(target)}, Ordner ${target.remoteDir}`;
  const text = [
    chosen.uploads > 0 && `${files(chosen.uploads)} (${bytes(chosen.size)}) nach ${where} hochladen.`,
    // "davon" refers to the uploads, so this follows them.
    chosen.foreign > 0 && `${chosen.foreign} davon ${chosen.foreign === 1
      ? 'überschreibt eine Datei, die nicht von dieser App stammt.' : 'überschreiben Dateien, die nicht von dieser App stammen.'}`,
    chosen.removes > 0 && `${files(chosen.removes)} ${chosen.removes === 1 ? 'wird' : 'werden'} auf dem Server ${chosen.uploads ? '' : `(${where}) `}gelöscht.`,
    chosen.edited > 0 && `Achtung: ${files(chosen.edited)} ${chosen.edited === 1 ? 'wurde' : 'wurden'} seit dem letzten Upload auf dem Server geändert; diese Änderungen gehen verloren.`,
  ].filter(Boolean).join(' ');
  confirmDialog('Jetzt hochladen?', text, 'Hochladen', () => call('execute', { planId: id, selected: chosen.paths }),
    { danger: chosen.removes > 0 || chosen.foreign > 0 || chosen.edited > 0 });
}

// MARK: Results and history

function problemList(title, problems) {
  return problems.length > 0 && h('div', null, h('strong', { class: 'small' }, `${title} (${problems.length})`),
    h('ul', { class: 'up-problems mono selectable' }, problems.slice(0, 50).map((p) => h('li', null, p)),
      problems.length > 50 && h('li', null, `… ${problems.length - 50} weitere`)));
}

function runCard(entry) {
  const check = entry.check;
  const checking = !check && view.phase === 'verifying' && view.lastRun?.entry.runId === entry.runId;
  const doubts = entry.error
    || (check && (check.error || check.cancelled || check.sftpProblems.length > 0 || check.http?.problems.length > 0));
  const [state, label] = entry.outcome === 'error' ? ['error', 'Fehler']
    : entry.outcome === 'cancelled' ? ['idle', 'Abgebrochen']
      : doubts ? ['warning', 'Hinweis'] : ['ok', 'OK'];
  const checkText = check && [
    !check.error && `Größen ${check.sftpChecked - check.sftpProblems.length} von ${check.sftpChecked} ok`,
    check.http && `Live identisch ${check.http.identical} von ${check.http.checked}`,
    check.http && `übersprungen ${check.http.skipped}`,
    check.cancelled && 'abgebrochen',
  ].filter(Boolean).join(', ');
  return h('section', { class: 'panel up-run' },
    h('div', { class: 'up-run-head' }, h('strong', null, formatTime(entry.startedAt)), h('span', { class: `chip ${state}` }, label),
      entry.replaced && h('span', { class: 'badge red' }, 'Alles ersetzt'),
      h('span', { class: 'muted small selectable' }, `${account(entry.target)} · ${entry.target.remoteDir}`)),
    h('div', { class: 'facts' },
      h('span', null, h('strong', null, 'Hochgeladen: '), entry.uploaded),
      h('span', null, h('strong', null, 'Gelöscht: '), entry.deleted),
      h('span', null, h('strong', null, 'Unverändert: '), entry.unchanged),
      h('span', null, h('strong', null, 'Größe: '), bytes(entry.bytes))),
    entry.error && h('div', { class: 'note error-text selectable' }, entry.error),
    check ? checkText && h('div', { class: 'note' }, `Prüfung: ${checkText}`)
      : entry.outcome === 'ok' && h('div', { class: 'note' }, checking ? 'Prüfung läuft …' : 'Nicht geprüft'),
    check?.error && h('div', { class: 'note error-text selectable' }, `Prüfung: ${check.error}`),
    check && problemList('Abweichende Größen', check.sftpProblems),
    check?.http && problemList('Abweichungen auf der öffentlichen Seite', check.http.problems));
}

function lastRunCard() {
  return view.lastRun?.profileId === profileId && runCard(view.lastRun.entry);
}

function historyList() {
  if (history.error) return h('div', { class: 'note error-text selectable', role: 'alert' }, history.error);
  if (!history.entries.length) return h('div', { class: 'note' }, 'Noch kein Upload mit diesem Profil.');
  return h('div', { class: 'up-list' }, history.entries.map(runCard));
}

// MARK: Dialogs

function deleteProfile(profile) {
  confirmDialog('Profil löschen?', `Das Profil „${profile.name}“ und sein Verlauf werden gelöscht. Auf dem Server und im Quellordner ändert sich nichts.`,
    'Löschen', () => call('delete_profile', { id: profile.id }), { danger: true });
}

const textInput = (state, key, props = {}) => h('input', {
  type: 'text', value: String(state[key] ?? ''), spellcheck: 'false', autocomplete: 'off', ...props,
  oninput: (e) => { state[key] = e.target.value; },
});

const errorNote = (message, id) => message && h('div', { class: 'note error-text', role: 'alert', id, tabindex: '-1' }, message);

/** Saves through `command`; asks first when the core says the upload target would change. */
async function saveWithConfirm(command, input, onSaved, onError) {
  const send = async (confirmTargetChange) => {
    try {
      const result = await invoke(command, { input, confirmTargetChange });
      if (result.kind === 'confirmTargetChange') confirmDialog('Ziel ändern?', result.message, 'Ändern', () => send(true));
      else await onSaved(result.id);
    } catch (error) {
      onError(String(error));
    }
  };
  await send(false);
}

function profileDialog(profile) {
  const s = {
    name: profile?.name ?? '',
    sourceDir: profile?.sourceDir ?? '',
    serverId: profile?.serverId ?? view.config.servers[0]?.id ?? '',
    remoteDir: profile?.remoteDir ?? '',
    exclude: (profile?.exclude ?? view.defaultExclude).join('\n'),
    protect: (profile?.protect ?? []).join('\n'),
    deleteRemoved: profile?.deleteRemoved ?? false,
    publicUrl: profile?.publicUrl ?? '',
    message: null,
  };
  const title = profile ? 'Profil bearbeiten' : 'Neues Profil';
  openDialog(title, (close, rerender) => {
    const area = (key, id, props = {}) => h('textarea', { id, rows: 4, value: s[key], spellcheck: 'false', ...props,
      oninput: (e) => { s[key] = e.target.value; } });
    const save = () => saveWithConfirm('save_profile', {
      id: profile?.id ?? '', name: s.name, sourceDir: s.sourceDir, serverId: s.serverId, remoteDir: s.remoteDir,
      exclude: s.exclude.split('\n'), protect: s.protect.split('\n'), deleteRemoved: s.deleteRemoved, publicUrl: s.publicUrl,
    }, async (id) => {
      close();
      await refresh();
      selectProfile(id);
    }, (message) => {
      s.message = message;
      rerender();
      document.getElementById('p-message')?.focus();
    });
    return {
      body: [
        h('h2', null, title),
        row('Name', textInput(s, 'name'), 'p-name'),
        row('Quellordner', h('div', { class: 'line' }, textInput(s, 'sourceDir', { id: 'p-source', placeholder: 'fertiger Ordner, z. B. ~/Sites/dist' }),
          button('Auswählen …', async () => { const path = await call('pick_folder'); if (path) { s.sourceDir = path; rerender(); } }, { id: 'p-source-pick' }))),
        row('Server', h('div', { class: 'line' },
          h('select', { id: 'p-server', class: 'spacer', 'aria-label': 'Server', onchange: (e) => { s.serverId = e.target.value; } },
            !s.serverId && h('option', { value: '', selected: true }, 'bitte wählen'),
            view.config.servers.map((server) => h('option', { value: server.id, selected: s.serverId === server.id }, `${server.name} (${account(server)})`))),
          button('Neuer Server …', () => serverDialog(null, (id) => { s.serverId = id; rerender(); }), { id: 'p-server-new' }))),
        row('Zielordner', textInput(s, 'remoteDir', { placeholder: '/example.com' }), 'p-remote'),
        h('div', { class: 'note' }, 'Ordner auf dem Server, der dem Quellordner entspricht. Er muss schon existieren.'),
        h('div', { class: 'field-col' }, h('label', { for: 'p-exclude' }, 'Ausschließen'), area('exclude', 'p-exclude'),
          h('div', { class: 'note' }, 'Eine Zeile je Muster; passende lokale Dateien werden nicht hochgeladen. Alles andere geht mit, auch versteckte Dateien und Ordner wie .htaccess. Soll z. B. .env mit, die Zeile hier löschen.')),
        h('div', { class: 'field-col' }, h('label', { for: 'p-protect' }, 'Schutzliste'), area('protect', 'p-protect'),
          h('div', { class: 'note' }, 'Pfade relativ zum Zielordner, ohne Platzhalter. Sie werden nie überschrieben oder gelöscht, z. B. admin oder uploads.')),
        h('label', { class: 'check-line' },
          h('input', { type: 'checkbox', id: 'p-delete', checked: s.deleteRemoved, onchange: (e) => { s.deleteRemoved = e.target.checked; } }),
          'Entfernte Dateien löschen'),
        h('div', { class: 'note' }, 'Löscht nur Dateien, die diese App selbst hochgeladen hat und die lokal nicht mehr da sind. Ordner bleiben.'),
        row('Öffentliche URL (optional)', textInput(s, 'publicUrl', { placeholder: 'https://example.com' }), 'p-url'),
        errorNote(s.message, 'p-message'),
      ],
      actions: [button('Abbrechen', close), button('Sichern', save, { id: 'p-save', cls: 'primary' })],
    };
  });
}

function serversDialog() {
  openDialog('Server', (close, rerender) => {
    const reload = async () => { await refresh(); rerender(); };
    return {
      body: [
        h('h2', null, 'Server'),
        view.config.servers.length ? h('div', null, view.config.servers.map((server) => h('div', { class: 'up-server' },
          h('div', null, h('strong', null, server.name), h('div', { class: 'muted small mono' }, account(server))),
          button('Bearbeiten', () => serverDialog(server, reload), { id: idFor(`server-edit:${server.id}`) }),
          button('Löschen', () => confirmDialog('Server löschen?',
            `Der Server „${server.name}“ und sein gespeichertes Passwort werden gelöscht.`, 'Löschen',
            async () => { await call('delete_server', { id: server.id }); await reload(); }, { danger: true }),
          { id: idFor(`server-delete:${server.id}`), cls: 'danger' }))))
          : h('div', { class: 'note' }, 'Noch kein Server angelegt.'),
      ],
      actions: [
        button('Neuer Server', () => serverDialog(null, reload), { id: 'l-new', cls: 'left', iconName: 'plus' }),
        button('Schließen', close, { cls: 'primary' }),
      ],
    };
  });
}

function serverDialog(server, onSaved) {
  const s = {
    name: server?.name ?? '', host: server?.host ?? '', port: server?.port ?? 22, user: server?.user ?? '',
    auth: server?.auth ?? 'password', keyPath: server?.keyPath ?? '', secret: '', secretSaved: server?.secretSaved ?? false,
    message: null, busy: false,
    // The connection test's answer, a server key it offered, and the one trusted here (saved with the rest).
    test: null, offeredKey: null, hostKey: '', hostKeyFor: '',
  };
  // An empty field means 22; anything else that is no port stays NaN and is reported.
  const port = () => {
    const text = String(s.port).trim();
    if (!text) return 22;
    return /^\d+$/.test(text) && Number(text) >= 1 && Number(text) <= 65535 ? Number(text) : NaN;
  };
  const badPort = 'Der Port muss eine Zahl von 1 bis 65535 sein.';
  const address = () => `${s.host.trim()}:${port()}`;
  const input = () => ({
    id: server?.id ?? '', name: s.name, host: s.host, port: port(), user: s.user, auth: s.auth,
    keyPath: s.keyPath, secret: s.secret, hostKey: s.hostKey && s.hostKeyFor === address() ? s.hostKey : '',
  });
  const title = server ? 'Server bearbeiten' : 'Neuer Server';
  openDialog(title, (close, rerender) => {
    const password = s.auth === 'password';
    const savedKey = server?.hostKey && `${server.host.trim()}:${server.port}` === address() ? server.hostKey : '';
    const trusted = s.hostKey && s.hostKeyFor === address() ? s.hostKey : '';
    const test = async () => {
      if (Number.isNaN(port())) {
        s.test = { cls: 'error-text', text: badPort };
        rerender();
        return;
      }
      s.busy = true; s.test = { cls: '', text: 'Verbinde …' }; s.offeredKey = null; rerender();
      // The answer belongs to the address that was tested, whatever is typed meanwhile.
      const tested = address();
      try {
        const result = await invoke('test_server', { input: input() });
        if (result.kind === 'unknownHostKey') {
          s.offeredKey = { fingerprint: result.fingerprint, address: tested, host: s.host.trim(), port: port() };
          s.test = { cls: 'orange', text: 'Der Server ist noch nicht bestätigt. Schlüssel prüfen, dann vertrauen und erneut testen.' };
        } else {
          s.test = { cls: 'ok-text', text: `${result.message}. Noch nicht gesichert: erst „Sichern“ übernimmt die Eingaben.` };
        }
      } catch (error) {
        s.test = { cls: 'error-text', text: String(error) };
      }
      s.busy = false; rerender();
    };
    const showError = (message) => {
      s.message = message;
      rerender();
      document.getElementById('s-message')?.focus();
    };
    const save = () => (Number.isNaN(port()) ? showError(badPort) : saveWithConfirm('save_server', input(), async (id) => {
      close();
      await refresh();
      await onSaved?.(id);
    }, showError));
    const offered = s.offeredKey;
    return {
      body: [
        h('h2', null, title),
        row('Name', textInput(s, 'name', { placeholder: 'z. B. Webspace' }), 's-name'),
        row('Server', textInput(s, 'host', { placeholder: 'ssh.strato.de' }), 's-host'),
        row('Port', textInput(s, 'port', { inputmode: 'numeric' }), 's-port'),
        row('Benutzer', textInput(s, 'user', { placeholder: 'z. B. example.com' }), 's-user'),
        row('Anmeldung', h('select', { onchange: (e) => { s.auth = e.target.value; rerender(); } },
          h('option', { value: 'password', selected: password }, 'Passwort'),
          h('option', { value: 'key', selected: !password }, 'SSH-Schlüssel')), 's-auth'),
        !password && row('Schlüsseldatei', h('div', { class: 'line' }, textInput(s, 'keyPath', { id: 's-key', placeholder: '~/.ssh/id_ed25519' }),
          button('Auswählen …', async () => { const path = await call('pick_file'); if (path) { s.keyPath = path; rerender(); } }, { id: 's-key-pick' }))),
        row(password ? 'Passwort' : 'Passphrase', h('input', { type: 'password', value: s.secret, autocomplete: 'off',
          // The stored secret belongs to the saved login method only.
          placeholder: s.secretSaved && s.auth === server.auth ? 'gespeichert – leer lassen zum Behalten' : (password ? '' : 'leer, wenn der Schlüssel keine hat'),
          oninput: (e) => { s.secret = e.target.value; } }), 's-secret'),
        h('div', { class: 'note' }, (password ? 'Das Passwort' : 'Die Passphrase') + ' liegt nur im Schlüsselbund des Systems, nie in einer Datei.',
          s.secretSaved && [' ', button(password ? 'Gespeichertes Passwort entfernen' : 'Gespeicherte Passphrase entfernen', async () => {
            try {
              await invoke('forget_secret', { serverId: server.id });
              s.secretSaved = false;
              await refresh();
            } catch (error) { s.message = String(error); }
            rerender();
          }, { id: 's-forget', cls: 'link' })]),
        row('Server-Schlüssel', h('div', { class: trusted || savedKey ? 'mono selectable' : 'muted' },
          trusted ? `${trusted} (hier bestätigt; wird mit „Sichern“ gespeichert)` : savedKey || 'wird beim ersten Verbindungstest bestätigt')),
        h('div', { class: 'line wrap' },
          button(s.busy ? 'Verbinde …' : 'Verbindung testen', test, { id: 's-test', disabled: s.busy, title: 'Testet die Eingaben dieses Dialogs; gesichert wird erst mit „Sichern“' }),
          h('span', { class: 'note' }, 'Speichert nichts.')),
        h('div', { class: `note ${s.test?.cls ?? ''}`, role: 'status', 'aria-live': 'polite' }, s.test?.text ?? ''),
        offered && h('div', { class: 'note-box warning' },
          h('strong', null, `Server-Schlüssel von ${offered.address}`),
          h('div', { class: 'fingerprint selectable' }, offered.fingerprint),
          h('div', { class: 'note' }, 'Vergleiche ihn mit der Angabe deines Hosters oder im Terminal mit:'),
          h('div', { class: 'fingerprint selectable' }, `ssh-keyscan -p ${offered.port} ${offered.host} | ssh-keygen -lf -`),
          h('div', { class: 'line' },
            button('Vertrauen und erneut testen', () => { s.hostKey = offered.fingerprint; s.hostKeyFor = offered.address; s.offeredKey = null; test(); }, { id: 's-trust', cls: 'primary' }),
            button('Nicht vertrauen', () => { s.offeredKey = null; s.test = null; rerender(); }, { id: 's-distrust' }))),
        errorNote(s.message, 's-message'),
      ],
      actions: [button('Abbrechen', close), button('Sichern', save, { id: 's-save', cls: 'primary', disabled: s.busy })],
    };
  });
}

/** The key a comparison or upload was stopped for. Closing without "Vertrauen" rejects it. */
function hostKeyDialog() {
  hostKeyOpen = true;
  const { serverId, fingerprint } = view.pendingHostKey;
  const server = view.config.servers.find((s) => s.id === serverId);
  let trusted = false;
  const { dialog } = openDialog('Server-Schlüssel bestätigen', (close) => ({
    body: [
      h('h2', null, 'Server-Schlüssel bestätigen'),
      h('p', { class: 'muted', style: 'margin:0' }, `Erste Verbindung zu ${server?.host}:${server?.port}. Der Server weist sich mit diesem Schlüssel aus:`),
      h('div', { class: 'fingerprint selectable' }, fingerprint),
      h('p', { class: 'note', style: 'margin:0' }, 'Vergleiche ihn mit der Angabe deines Hosters oder im Terminal mit:'),
      h('div', { class: 'fingerprint selectable' }, `ssh-keyscan -p ${server?.port} ${server?.host} | ssh-keygen -lf -`),
      h('p', { class: 'note', style: 'margin:0' }, 'Nach dem Bestätigen bricht jede Verbindung ab, falls sich der Schlüssel später ändert.'),
    ],
    actions: [
      button('Abbrechen', close),
      button('Vertrauen', async () => { trusted = true; await call('trust_host_key', { serverId, fingerprint }); close(); }, { cls: 'primary' }),
    ],
  }));
  dialog.addEventListener('close', async () => {
    if (!trusted) await call('reject_host_key');
    hostKeyOpen = false;
  });
}

// MARK: Start

async function start() {
  await listen('changed', refresh);
  await listen('progress', (event) => {
    if (!view || view.phase === 'idle') return;
    view.progress = event.payload;
    showProgress(event.payload);
  });
  // A hidden window gets no events; shown again, it fetches what it missed.
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'visible' && view) refresh();
  });
  await refresh();
}

start();
