/* Server list, groups, SSH sessions and recent places. Everything points to the server id. */
import { computed, reactive } from 'vue';
import { backend, type Server, type ServerId, type SessionState, type Src } from '../backend';
import { tr } from '../i18n';
import { collator } from '../util/format';
import { isLocal } from '../util/paths';
import { ui } from './prefs';
import { choiceBox, toast } from './overlay';
import { transfersOn } from './queue';

export const servers = reactive<Server[]>([]);
export const groupOrder = reactive<string[]>([]);
/** Groups made by hand that have no servers yet: they stay until they get one or are deleted. */
export const emptyGroups = reactive(new Set<string>());
/** Session state per server and user: `id|user`. */
export const sessions = reactive<Record<string, SessionState>>({});
export const recent = reactive<ServerId[]>([]);
export const lastUsed = reactive<Record<ServerId, number>>({});
let useTick = 10;
export const recentDirs = reactive<{ src: Src; user: string; path: string }[]>([]);

export const srvBy = (id: ServerId | null | undefined) => (id ? servers.find(s => s.id === id) : undefined);
export const srvByCode = (code: string) => servers.find(s => s.code === code);
export const label = (src: Src) => (isLocal(src) ? tr('Этот ПК') : srvBy(src)?.code ?? '?');
export const sessionOf = (id: ServerId, user: string) => sessions[id + '|' + user];

const RANK: Record<SessionState, number> = { live: 3, wait: 2, bad: 1 };
/** The best state of any of the server's sessions: drives the dot in the sidebar. */
export function srvState(id: ServerId): SessionState | '' {
  let best: SessionState | '' = '';
  for (const [k, st] of Object.entries(sessions)) if (k.startsWith(id + '|') && (!best || RANK[st] > RANK[best])) best = st;
  return best;
}
export const newServerId = () => 's-' + crypto.randomUUID().slice(0, 8);

export async function loadServers() {
  const cfg = await backend.serversLoad();
  servers.splice(0, servers.length, ...cfg.servers);
  // A blank name (a hand-edited file) would be a group nobody can see the name of.
  groupOrder.splice(0, groupOrder.length, ...cfg.groups.filter(g => g.trim()));
  // A saved group without servers can only be one made by hand.
  const used = new Set(servers.map(s => s.group));
  emptyGroups.clear();
  for (const g of groupOrder) if (!used.has(g)) emptyGroups.add(g);
}
export function saveServers() {
  // A group lives as long as it has servers: an emptied or renamed one leaves the order too.
  // One made by hand stays empty until its first server; after that it follows the same rule.
  const used = new Set(servers.map(s => s.group));
  for (const g of used) emptyGroups.delete(g);
  for (const g of emptyGroups) used.add(g);
  groupOrder.splice(0, groupOrder.length, ...groupOrder.filter(g => used.has(g)));
  for (const g of used) if (!groupOrder.includes(g)) groupOrder.push(g);
  // A new group under an old name starts expanded.
  for (const g of Object.keys(ui.closed)) if (!used.has(g)) delete ui.closed[g];
  return backend.serversSave({ servers: servers.map(s => ({ ...s, users: s.users.map(u => ({ ...u })) })), groups: [...groupOrder] });
}

/** Recent servers and folders for session.json. */
export interface RecentState { recent: ServerId[]; lastUsed: Record<ServerId, number>; useTick: number; recentDirs: { src: Src; user: string; path: string }[] }
export function recentSnapshot(): RecentState {
  const keep = (src: Src) => isLocal(src) || !!srvBy(src);
  return {
    recent: recent.filter(keep),
    lastUsed: Object.fromEntries(Object.entries(lastUsed).filter(([id]) => keep(id))),
    useTick,
    recentDirs: recentDirs.filter(d => keep(d.src)).map(d => ({ ...d })),
  };
}
export function restoreRecent(r: Partial<RecentState>) {
  recent.splice(0, recent.length, ...(r.recent ?? []).filter(id => srvBy(id)));
  Object.assign(lastUsed, r.lastUsed ?? {});
  useTick = Math.max(useTick, r.useTick ?? 0);
  recentDirs.splice(0, recentDirs.length, ...(r.recentDirs ?? []).filter(d => isLocal(d.src) || srvBy(d.src)));
}

export function touchRecent(id: ServerId) {
  const k = recent.indexOf(id);
  if (k >= 0) recent.splice(k, 1);
  recent.unshift(id);
  if (recent.length > 6) recent.pop();
  lastUsed[id] = ++useTick;
}
export function touchDir(src: Src, user: string, path: string) {
  const k = recentDirs.findIndex(d => d.src === src && d.path === path);
  if (k >= 0) recentDirs.splice(k, 1);
  recentDirs.unshift({ src, user, path });
  if (recentDirs.length > 10) recentDirs.pop();
}

/** "Manual" keeps the order of the list itself: servers.json stores it as is. */
export const sortedServers = (list: Server[]) =>
  ui.sideSort === 'manual' ? [...list]
    : [...list].sort((a, b) => (ui.sideSort === 'recent' ? (lastUsed[b.id] || 0) - (lastUsed[a.id] || 0) : 0) || collator.compare(a.code, b.code));

/** Group names in sidebar order: the saved order first, then the ones that are only in the list. */
export function groupNames(): string[] {
  return [...groupOrder, ...new Set(servers.map(s => s.group).filter(g => !groupOrder.includes(g)))];
}

/** Puts a group before another one (or at the end when `before` is null) and saves the order. */
export function moveGroup(name: string, before: string | null) {
  const order = groupNames().filter(n => n !== name);
  const at = before ? order.indexOf(before) : -1;
  if (at < 0) order.push(name); else order.splice(at, 0, name);
  groupOrder.splice(0, groupOrder.length, ...order);
  saveServers().catch(() => toast('Не удалось сохранить порядок групп', 'bad'));
}

/** Rewrites the list in the order the sidebar shows it and makes that order the manual one. */
function freezeOrder() {
  if (ui.sideSort === 'manual') return;
  const list = groupNames().flatMap(g => sortedServers(servers.filter(s => s.group === g)));
  servers.splice(0, servers.length, ...list);
  ui.sideSort = 'manual';
  toast('Сортировка: вручную', 'info', null, 2200);
}

/**
 * Moves a server to a group. With `before` (a server id, or null for the end of the group) it also
 * takes that place, which turns the manual order on; without it only the group changes.
 */
export function moveServer(id: ServerId, group: string, before?: ServerId | null) {
  const s = srvBy(id);
  if (!s || (s.group === group && before === undefined)) return;
  if (before !== undefined) freezeOrder();
  servers.splice(servers.indexOf(s), 1);
  s.group = group;
  let at = before ? servers.findIndex(x => x.id === before) : -1;
  if (at < 0) {
    const last = servers.map(x => x.group).lastIndexOf(group);
    at = last < 0 ? servers.length : last + 1;
  }
  servers.splice(at, 0, s);
  saveServers().catch(() => toast('Не удалось сохранить список серверов', 'bad'));
}

/** Renames a group; a name that is already taken merges the two, in the place of the existing one. */
export function renameGroup(from: string, to: string) {
  to = to.trim();
  if (!to || to === from) return;
  const merge = groupNames().includes(to);
  if (!merge) { const k = groupOrder.indexOf(from); if (k >= 0) groupOrder[k] = to; }
  if (emptyGroups.delete(from) && !merge) emptyGroups.add(to);
  for (const s of servers) if (s.group === from) s.group = to;
  if (ui.closed[from] !== undefined) { if (!merge) ui.closed[to] = ui.closed[from]; delete ui.closed[from]; }
  saveServers().catch(() => toast('Не удалось сохранить список серверов', 'bad'));
  void moveAiMode(from, merge ? null : to);
  toast(tr(merge ? 'Группа «{a}» объединена с «{b}»' : 'Группа «{a}» переименована в «{b}»', { a: from, b: to }), 'ok');
}

/** The agents' mode follows a renamed group; merged into another one, the group takes that one's mode. */
export async function moveAiMode(from: string, to: string | null) {
  try {
    const p = await backend.aiPolicyGet();
    const mode = p.groups[from];
    if (!mode) return;
    delete p.groups[from];
    if (to !== null) p.groups[to] = mode;
    await backend.aiPolicySet(p);
  } catch {
    toast('Не удалось сохранить настройки агентов', 'bad');
  }
}

export const sideGroups = computed(() => {
  const q = ui.search.trim().toLowerCase();
  return groupNames().map(name => {
    const all = servers.filter(s => s.group === name);
    const items = sortedServers(all.filter(s => !q || `${s.code} ${s.description} ${s.host}`.toLowerCase().includes(q)));
    const live = all.filter(s => srvState(s.id) === 'live').length;
    return { name, items, total: all.length, live, closed: !q && !!ui.closed[name] };
  }).filter(g => g.items.length || (!q && (g.total || emptyGroups.has(g.name))));
});

/** Makes an empty group at the end of the list; an existing name is only shown, not doubled. */
export function addGroup(name: string) {
  name = name.trim();
  if (!name) return;
  if (groupNames().includes(name)) { ui.closed[name] = false; toast(tr('Группа «{g}» уже есть', { g: name }), 'info'); return; }
  emptyGroups.add(name);
  groupOrder.push(name);
  saveServers().catch(() => toast('Не удалось сохранить список серверов', 'bad'));
}
export const toggleGroup = (name: string) => { ui.closed[name] = !ui.closed[name]; };
export function collapseAllGroups(v: boolean) { for (const g of sideGroups.value) ui.closed[g.name] = v; }

export function srvTitle(s: Server | undefined) {
  if (!s) return '';
  const st = srvState(s.id);
  const t = tr(st === 'live' ? 'подключён' : st === 'bad' ? 'не отвечает' : st === 'wait' ? 'подключение…' : 'не подключён');
  return `${s.code} · ${s.description}\n${s.defaultUser}@${s.host}${s.port !== 22 ? ':' + s.port : ''} · ${t}`;
}

export async function disconnect(id: ServerId) {
  const s = srvBy(id);
  const n = transfersOn(id, true);
  let cancel = false;
  if (n) {
    const r = await choiceBox(tr('У {c} идут передачи: {n}', { c: s?.code ?? id, n }), 'На паузе они продолжатся после нового подключения.', 'На паузу', 'Отменить передачи');
    if (!r) return;
    cancel = r === 'alt';
  }
  // Also closes the separate transfer connection.
  await backend.transferDetach(id, undefined, cancel).catch(() => undefined);
  await backend.sshDisconnect(id);
  if (s) toast(tr('Отключено от {c}', { c: s.code }), 'info');
}

export function initServers() {
  backend.onSshStatus((server, user, state) => {
    const k = server + '|' + user;
    if (state) sessions[k] = state; else delete sessions[k];
  });
}
