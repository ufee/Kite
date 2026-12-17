/* Import and export of the server list as servers.json. Servers are matched by code. */
import { computed } from 'vue';
import { backend, isBackendError, type ImportServer, type Server, type ServerId, type ServerUser } from '../backend';
import { lang, tr, trn } from '../i18n';
import { collator, copyText, MB } from '../util/format';
import { ask, closeDlg, dlg, toast } from './overlay';
import { groupOrder, newServerId, saveServers, servers, srvByCode } from './servers';
import { ui } from './prefs';
import { canDropServers, dropServer, warnRouteChange } from './serverCard';
import { jumpRoute } from '../util/jumps';
import { jumpWords } from '../backend/jumpWords';

/** A stable id for each potential addition, even when the preview is re-sorted. */
type Parsed = ImportServer & { id: ServerId };
type Status = 'new' | 'changed' | 'same' | 'removed';

/** Shown as an example in the import tab. It overlaps the demo list, so the diff has every kind of row. */
export const SAMPLE = JSON.stringify({
  version: 1,
  groups: [
    { name: 'Production', servers: [
      { code: 'web1', description: 'Главный веб-сервер', host: '203.0.113.17', port: 22, users: [{ name: 'root', default: true }, { name: 'admin', key: 'id_ed25519' }, { name: 'deploy', key: 'deploy_ed25519' }] },
      { code: 'web2', description: 'Второй веб-узел', host: '203.0.113.18', port: 2222, users: [{ name: 'root', default: true }, { name: 'admin', key: 'id_ed25519' }, { name: 'deploy', key: 'deploy_ed25519' }] },
      { code: 'cache1', description: 'Redis и Memcached', host: '203.0.113.25', port: 22, users: [{ name: 'root', default: true }, { name: 'admin', key: 'id_ed25519' }] },
    ] },
    { name: 'Staging', servers: [
      { code: 'stage1', description: 'Тестовый веб и превью веток', host: '198.51.100.3', port: 22, users: [{ name: 'root', default: true }] },
      { code: 'qa1', description: 'Автотесты', host: '198.51.100.30', port: 22, users: [{ name: 'root', default: true }, { name: 'deploy', key: 'deploy_ed25519' }] },
    ] },
    { name: 'Дом', servers: [
      { code: 'nas', description: 'NAS и медиа', host: '192.0.2.10', port: 22, users: [{ name: 'root', default: true }] },
    ] },
  ],
}, null, 2);

const AGENT_FORMAT = `{
  "version": 1,
  "groups": [
    { "name": "Production", "servers": [
      { "code": "web1", "description": "Web", "host": "203.0.113.17", "port": 22,
        "users": [ { "name": "root", "default": true }, { "name": "deploy", "key": "deploy_ed25519" } ] }
    ] }
  ]
}`;
const AGENT_PROMPT = {
  ru: `Собери из моих заметок о серверах файл servers.json для импорта в Kite.
Формат:
${AGENT_FORMAT}
Правила. code: уникальное имя сервера. description: коротко, что на сервере. key: только имя файла ключа из ~/.ssh, без пути. Без паролей, токенов и приватных ключей.`,
  en: `Build a servers.json file for importing into Kite from my notes about the servers.
Format:
${AGENT_FORMAT}
Rules. code: unique server name. description: briefly what runs on the server. key: only the key file name from ~/.ssh, no path. No passwords, tokens or private keys.`,
};

/** Every group with servers in the sidebar's group order, whatever the search: the export takes them all. */
export const allGroups = computed(() => {
  const names = [...groupOrder, ...new Set(servers.map(s => s.group).filter(g => !groupOrder.includes(g)))];
  return names.map(name => ({ name, total: servers.filter(s => s.group === name).length })).filter(g => g.total);
});

/** The value of "New group…" in the import's group picker: no real group name holds a NUL. */
export const NEW_GROUP = '\0new';
type ImportData = Record<string, any>;
/** Where the import puts the servers: '' keeps the groups of the file. */
export const intoOf = (d: ImportData): string => (d.target === NEW_GROUP ? d.newName.trim() : d.target);
/** The file's servers with the group they will land in. */
export const parsedOf = (d: ImportData): Parsed[] | null => {
  const into = intoOf(d);
  return d.raw && (d.raw as Parsed[]).map(s => ({ ...s, group: into || s.group || tr('Без группы') }));
};

/**
 * With a group the dialog works on it alone: the export ticks only that group, the import puts every
 * server of the file into it, and "delete the missing ones" looks only inside it. The import's group
 * can be changed in the dialog, a new one included.
 */
export function openImport(tab: 'import' | 'export' = 'import', group?: string) {
  const sel: Record<string, boolean> = {};
  for (const g of allGroups.value) sel[g.name] = !group || g.name === group;
  ask('import', {
    tab, fileName: '', text: '', raw: null, err: '', removeMissing: false, over: false, exportGroups: sel, exportUsers: true, target: group ?? '', newName: '',
  });
}

/** The core checks the file (version, code, duplicates); the diff with the list is made here. */
export async function parseImport(text: string, fileName: string) {
  const d = dlg.value!.data;
  d.text = text; d.fileName = fileName; d.raw = null; d.err = '';
  const read = ++reads;
  try {
    const list = await backend.importRead(text);
    if (read === reads) d.raw = list.map(s => ({ ...s, id: newServerId() }));
  } catch (e) {
    if (read === reads) d.err = isBackendError(e) ? e.title : String(e);
  }
}
/** A slower read of an earlier file must not land over a newer one. */
let reads = 0;

export const impDiff = computed(() => {
  const d = dlg.value;
  const parsed = d?.kind === 'import' ? parsedOf(d.data) : null;
  // A new group without a name yet: no preview rather than one for the groups of the file.
  if (!d || !parsed || (d.data.target === NEW_GROUP && !intoOf(d.data))) return null;
  const into = intoOf(d.data);
  const rows: { s: Server; status: Status; text: string }[] = [];
  // Resolve codes against the whole batch and all existing groups, not the current row order.
  const proposed = new Map(servers.map(s => [s.code, s]));
  const ids = new Map(parsed.map(s => [s.code, proposed.get(s.code)?.id ?? s.id]));
  for (const p of parsed) {
    const cur = proposed.get(p.code);
    // An unresolved name stays invalid until validation, never equivalent to direct access.
    const jumpServerId = p.jumpServer === undefined ? cur?.jumpServerId ?? null
      : p.jumpServer === null ? null : ids.get(p.jumpServer) ?? proposed.get(p.jumpServer)?.id ?? '';
    const s: Server = {
      ...(cur ?? { id: p.id, keyMode: 'auto', keyFile: '', authPass: false, startDir: '', keepalive: 30 }),
      code: p.code, group: p.group, description: p.desc, host: p.host, port: p.port, users: p.users, defaultUser: p.defUser, jumpServerId,
    };
    proposed.set(s.code, s);
    const via = p.jumpServer ? tr('через {c}', { c: p.jumpServer }) : tr('напрямую');
    if (!cur) { rows.push({ s, status: 'new', text: tr('новый') + (p.jumpServer ? ` · ${via}` : '') }); continue; }
    const ch: string[] = [];
    if ((cur.jumpServerId ?? null) !== jumpServerId) ch.push(via);
    if (cur.host !== s.host) ch.push(tr('адрес {a} → {b}', { a: cur.host, b: s.host }));
    if (cur.port !== s.port) ch.push(tr('порт {a} → {b}', { a: cur.port, b: s.port }));
    if (cur.description !== s.description) ch.push(tr('описание'));
    if (cur.group !== s.group) ch.push(tr('группа'));
    const sig = (us: ServerUser[], def: string) => us.map(u => u.name + ':' + u.key).join() + '|' + def;
    if (sig(cur.users, cur.defaultUser) !== sig(s.users, s.defaultUser)) ch.push(tr('пользователи'));
    rows.push({ s, status: ch.length ? 'changed' : 'same', text: ch.length ? ch.join(', ') : tr('без изменений') });
  }
  const missing = servers.filter(s => !ids.has(s.code) && (!into || s.group === into));
  if (d.data.removeMissing) for (const s of missing) {
    proposed.delete(s.code);
    rows.push({ s, status: 'removed', text: tr('будет удалён') });
  }
  const order: Record<Status, number> = { new: 0, changed: 1, removed: 2, same: 3 };
  rows.sort((a, b) => order[a.status] - order[b.status] || collator.compare(a.s.code, b.s.code));
  const count = (st: Status) => rows.filter(r => r.status === st).length;
  return { rows, proposed: [...proposed.values()], nNew: count('new'), nChanged: count('changed'), nSame: count('same'), nRemoved: count('removed'), missing: missing.length };
});
export const statusColor = (st: Status) => ({ new: 'var(--ok)', changed: 'var(--warn)', removed: 'var(--bad)', same: 'var(--line2)' })[st];

export function impFile(ev: Event | DragEvent) {
  const d = dlg.value!.data;
  const f = (ev.target as HTMLInputElement | null)?.files?.[0] || (ev as DragEvent).dataTransfer?.files?.[0];
  d.over = false;
  if (!f) return;
  if (f.size > 2 * MB) { d.err = tr('Файл больше 2 МБ'); return; }
  f.text().then(text => parseImport(text, f.name));
}
export async function impPaste() {
  try { parseImport(await navigator.clipboard.readText(), tr('из буфера обмена')); } catch { toast('Нет доступа к буферу', 'bad'); }
}

/** Validate the final graph before touching cards, transfers or passwords. Shorten already
 *  checked paths in the temporary index so a long chain takes linear time. */
function routeProblem(list: Server[], all: Server[]): string {
  const byId = new Map(all.map(s => [s.id, s]));
  for (const s of list) {
    if (byId.get(s.id)?.jumpServerId == null) continue;
    const { hops, error } = jumpRoute(byId, s);
    if (error) return jumpWords(error.problem, error.server);
    for (const card of [s, ...hops]) byId.set(card.id, { ...card, jumpServerId: null });
  }
  return '';
}

export async function applyImport() {
  const diff = impDiff.value, d = dlg.value?.data;
  if (!diff || !d || (d.target === NEW_GROUP && !intoOf(d))) return;
  const removed = diff.rows.filter(r => r.status === 'removed').map(r => r.s.id);
  if (!canDropServers(removed, diff.proposed)) return;
  const problem = routeProblem(diff.proposed, diff.proposed);
  if (problem) { toast(problem, 'bad'); return; }
  const changedRoutes: ServerId[] = [];
  for (const { s, status } of diff.rows) {
    if (status === 'removed') { await dropServer(s.id); continue; }
    if (status === 'same') continue;
    if (!groupOrder.includes(s.group)) groupOrder.push(s.group);
    if (status === 'new') {
      servers.push(s);
    } else {
      const cur = srvByCode(s.code)!;
      if ((cur.jumpServerId ?? null) !== s.jumpServerId || cur.host !== s.host || cur.port !== s.port || cur.defaultUser !== s.defaultUser) changedRoutes.push(cur.id);
      // The keychain holds the password of the default user only.
      if (cur.authPass && cur.defaultUser !== s.defaultUser) await backend.secretDelete(cur.id, cur.defaultUser).catch(() => undefined);
      Object.assign(cur, s);
    }
  }
  await saveServers();
  closeDlg(true);
  const parts = [diff.nNew && tr('{n} новых', { n: diff.nNew }), diff.nChanged && tr('{n} изменено', { n: diff.nChanged }), diff.nRemoved && tr('{n} удалено', { n: diff.nRemoved })].filter(Boolean);
  toast(tr('Импорт: {x}', { x: parts.join(', ') || tr('без изменений') }), 'ok');
  warnRouteChange(changedRoutes);
}

/** servers.json for the given servers, in the sidebar's group order. No passwords; key paths stay out (import takes names only). */
function serversJson(list: Server[], users = true) {
  const problem = routeProblem(list, servers);
  if (problem) return { json: '', problem };
  // Even a single-card export can refer to a server outside the selection by its portable code.
  const codes = new Map(servers.map(s => [s.id, s.code]));
  // By code, not by the sidebar's sort: the same list gives the same file. The manual order is the list's own, so it stays.
  const order = (l: Server[]) => (ui.sideSort === 'manual' ? l : l.sort((a, b) => collator.compare(a.code, b.code)));
  const groups = allGroups.value.map(g => g.name).filter(n => list.some(s => s.group === n)).map(name => ({
    name,
    servers: order(list.filter(s => s.group === name)).map(s => ({
      code: s.code, description: s.description, host: s.host, port: s.port,
      // Omission preserves a route on import. An export must restore Direct, too.
      jumpServer: s.jumpServerId == null ? null : codes.get(s.jumpServerId)!,
      ...(users ? { users: s.users.map(u => ({ name: u.name, ...(u.name === s.defaultUser ? { default: true } : {}), ...(u.key !== 'auto' && !/[\\/:]/.test(u.key) ? { key: u.key } : {}) })) } : {}),
    })),
  }));
  return { json: JSON.stringify({ version: 1, groups }, null, 2), problem: '' };
}
const exportData = computed(() => {
  const d = dlg.value;
  return d?.kind === 'import' ? serversJson(servers.filter(s => d.data.exportGroups[s.group]), d.data.exportUsers) : { json: '', problem: '' };
});
export const exportJson = computed(() => exportData.value.json);
export const exportProblem = computed(() => exportData.value.problem);

/** Copies a server, a group or the whole list as servers.json. */
export async function copyJson(what: { id: ServerId } | { group: string } | null) {
  const list = !what ? servers : 'id' in what ? servers.filter(s => s.id === what.id) : servers.filter(s => s.group === what.group);
  if (!list.length) return;
  const { json, problem } = serversJson(list);
  if (problem) { toast(problem, 'bad'); return; }
  await copyText(json);
  toast(tr('JSON скопирован: {n}', { n: trn(list.length, 'сервер|сервера|серверов') }), 'ok');
}
/** The clipboard text when it looks like servers.json (an object with groups), else ''. The core checks the rest. */
export async function clipJson(): Promise<string> {
  try {
    const text = (await navigator.clipboard.readText()).trim();
    if (!text.startsWith('{') || text.length > 2 * MB) return '';
    const j = JSON.parse(text);
    return Array.isArray(j?.groups) ? text : '';
  } catch { return ''; }
}
/** Pastes servers.json from the clipboard: the import dialog shows what changes before anything is saved. */
export async function pasteJson(group?: string) {
  const text = await clipJson();
  if (!text) { toast('В буфере нет JSON серверов', 'bad'); return; }
  openImport('import', group);
  void parseImport(text, tr('из буфера обмена'));
}
export const exportCount = computed(() => {
  const d = dlg.value;
  return d?.kind === 'import' ? servers.filter(s => d.data.exportGroups[s.group]).length : 0;
});
export async function saveExport() {
  try {
    const path = await backend.exportWrite(exportJson.value);
    if (path) toast(tr('Сохранено: {p}', { p: path }), 'ok');
  } catch (e) { toast(isBackendError(e) ? e.title : String(e), 'bad'); }
}
export async function copyExport() { await copyText(exportJson.value); toast('JSON скопирован', 'ok'); }
export async function copyAgent() { await copyText(AGENT_PROMPT[lang.value]); toast('Задание скопировано', 'ok'); }
