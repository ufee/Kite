/* AI agents through kite-cli: their requests wait in a dialog, their running commands show in the status bar. */
import { ref } from 'vue';
import { backend, type AiAnswer, type AiAsk, type AiRunning, type ImportServer } from '../backend';
import { tr } from '../i18n';
import { ask, dropDialogs, toast } from './overlay';
import { groupOrder, newServerId, saveServers, servers, srvBy, srvByCode } from './servers';

export const aiRunning = ref<AiRunning[]>([]);

/** The dialog answers; closing it any other way (Esc, the 2-minute limit) declines. */
function openAsk(req: AiAsk) {
  const answer = (a: AiAnswer | null | undefined) => backend.aiAnswer(req.id, a ?? { answer: 'deny' }).catch(() => undefined);
  if (req.auto && req.kind === 'add') {
    // No confirmation for this group: save at once, the toast tells what came in.
    void aiAddServers(req.servers, req.group, true).then(codes => answer(codes.length ? { answer: 'added', codes } : { answer: 'deny' }));
    return;
  }
  if (req.auto && req.kind === 'update') {
    void aiUpdateServer(req, true).then(ok => answer({ answer: ok ? 'updated' : 'deny' }));
    return;
  }
  ask<AiAnswer>('agent', { ...req }).then(answer);
}

export function initAi() {
  backend.onAiAsk(openAsk);
  backend.onAiGone(ids => dropDialogs('agent', d => ids.includes(d.id)));
  backend.onAiRunning(list => { aiRunning.value = list; });
  // A reloaded window, or one shown from the tray: requests that came while it was away.
  backend.aiPending().then(list => list.forEach(openAsk), () => undefined);
  backend.aiRunning().then(list => { aiRunning.value = list; }, () => undefined);
}

export function aiStopAll() {
  backend.aiStopAll().then(() => toast('Команды агентов остановлены', 'ok'), () => undefined);
}

/** Saves the servers an agent proposed; codes taken meanwhile are skipped. Returns the codes saved. */
export async function aiAddServers(list: ImportServer[], group: string, auto = false): Promise<string[]> {
  const fresh = list.filter(s => !servers.some(x => x.code.toLowerCase() === s.code.toLowerCase()));
  if (!fresh.length) return [];
  if (!groupOrder.includes(group)) groupOrder.push(group);
  for (const s of fresh) {
    servers.push({
      id: newServerId(), code: s.code, group, description: s.desc, host: s.host, port: s.port, users: s.users,
      defaultUser: s.defUser, keyMode: 'auto', keyFile: '', authPass: false, startDir: '', keepalive: 30,
    });
  }
  try {
    await saveServers();
  } catch {
    // Not saved: nothing was added for the agent either.
    for (const s of fresh) { const k = servers.indexOf(srvByCode(s.code)!); if (k >= 0) servers.splice(k, 1); }
    toast('Не удалось сохранить список серверов', 'bad');
    return [];
  }
  toast(tr(auto ? 'ИИ-агент добавил серверов: {n}' : 'Добавлено серверов: {n}', { n: fresh.length }), 'ok');
  return fresh.map(s => s.code);
}

/** Applies an agent's change to one card: the new address or port, one more user. Nothing else
 *  changes; the old address keeps its known_hosts record, as with a change made by hand. */
export async function aiUpdateServer(req: AiAsk, auto = false): Promise<boolean> {
  const s = srvBy(req.serverId);
  if (!s) return false;
  const was = { host: s.host, port: s.port, users: s.users };
  if (req.changed.includes('host')) s.host = req.host;
  if (req.changed.includes('port')) s.port = req.port;
  if (req.changed.includes('user') && req.user && !s.users.some(u => u.name === req.user)) s.users = [...s.users, { name: req.user, key: 'auto' }];
  try {
    await saveServers();
  } catch {
    Object.assign(s, was);
    toast('Не удалось сохранить список серверов', 'bad');
    return false;
  }
  toast(tr(auto ? 'ИИ-агент изменил {c}' : '{c} сохранён', { c: s.code }), 'ok');
  return true;
}

/* ---------- What the person sees of a command ---------- */

/** Bidi controls and invisible characters: they can make a command read differently from what runs. */
const HIDDEN = /[\u00AD\u061C\u180E\u200B-\u200F\u202A-\u202E\u2060-\u2064\u2066-\u206F\uFEFF]/;
export interface Piece { t: string; mark: boolean }

/** The text with every control, bidi and invisible character shown as a visible mark. */
export function reveal(text: string): { pieces: Piece[]; marked: boolean } {
  const pieces: Piece[] = [];
  let plain = '', marked = false;
  const mark = (t: string) => { if (plain) pieces.push({ t: plain, mark: false }); plain = ''; pieces.push({ t, mark: true }); marked = true; };
  for (const ch of text) {
    const c = ch.codePointAt(0)!;
    if (ch === '\n' || ch === '\t') plain += ch;
    else if (c === 0x1b) mark('ESC');
    else if (c < 0x20) mark('^' + String.fromCharCode(c + 64));
    else if (c === 0x7f || (c >= 0x80 && c < 0xa0) || HIDDEN.test(ch)) mark('U+' + c.toString(16).toUpperCase().padStart(4, '0'));
    else plain += ch;
  }
  if (plain) pieces.push({ t: plain, mark: false });
  return { pieces, marked };
}
