/* Server card: add, edit, test and delete a server. The card edits a copy; saving writes the whole list. */
import { nextTick } from 'vue';
import { backend, isBackendError, type Server, type ServerDraft, type ServerId } from '../backend';
import { tr, trn } from '../i18n';
import { ask, choiceBox, closeDlg, confirmBox, dlg, dlgOf, nameBox, toast } from './overlay';
import { addGroup, emptyGroups, groupOrder, moveAiMode, moveServer, newServerId, recent, renameGroup, saveServers, servers, sessions, srvBy } from './servers';
import { paneFor, panes, setSource } from './panes';
import { terms } from './terms';
import { transfersOn } from './queue';
import { ui } from './prefs';
import { jumpDependents, jumpRoute } from '../util/jumps';
import { jumpWords } from '../backend/jumpWords';

type Card = Record<string, any>;

export async function openServer(id: ServerId | null, focusNewUser = false, group?: string) {
  const s = srvBy(id);
  const d: Card = s
    ? {
        id: s.id, code: s.code, group: s.group, desc: s.description, host: s.host, port: s.port,
        users: s.users.map(u => ({ ...u })), defUser: s.defaultUser, keyMode: s.keyMode, keyFile: s.keyFile,
        pass: '', install: !s.authPass, hasPass: s.authPass, busy: false, adv: false,
        keepalive: s.keepalive, startDir: s.startDir, fp: null, test: null, errs: {},
      }
    : {
        id: null, code: '', group: group ?? groupOrder[0] ?? tr('Без группы'), desc: '', host: '', port: 22,
        users: [{ name: 'root', key: 'auto' }], defUser: 'root', keyMode: 'auto', keyFile: '',
        pass: '', install: true, hasPass: false, busy: false, adv: false, keepalive: 30, startDir: '', fp: null, test: null, errs: {},
      };
  d.jumpServerId = s?.jumpServerId ?? null;
  if (focusNewUser) d.users.push({ name: '', key: 'auto' });
  ask('server', d);
  const live = dlg.value!.data; // the reactive copy the dialog renders
  nextTick(() => document.querySelector<HTMLInputElement>(focusNewUser ? '.urow:last-child input' : '.dlg input')?.focus());
  // Linux without a Secret Service: no password-only servers, the key always goes on the server.
  backend.secretsAvailable().then(ok => { if (!ok) { live.noStore = true; live.install = true; } }, () => undefined);
  if (s) live.fp = await backend.hostkeyKnown(s.host, s.port).catch(() => null);
}

export function addUser(d: Card) {
  d.users.push({ name: '', key: 'auto' });
  nextTick(() => document.querySelector<HTMLInputElement>('.urow:last-child input')?.focus());
}
export function removeUser(d: Card, k: number) {
  const [u] = d.users.splice(k, 1);
  if (u.name === d.defUser) d.defUser = d.users[0]?.name || '';
}

function draftOf(d: Card): ServerDraft {
  const user = d.defUser || 'root';
  const key = d.users.find((u: { name: string }) => u.name === user)?.key;
  const named = key && key !== 'auto';
  return {
    id: d.id, code: d.code.trim(), host: d.host.trim(), port: +d.port, user, jumpServerId: d.jumpServerId ?? null,
    keyMode: named ? 'file' : d.keyMode, keyFile: named ? key : d.keyFile, password: d.pass, authPass: !!srvBy(d.id)?.authPass,
  };
}

function routeError(d: Card) {
  const { error } = jumpRoute(new Map(servers.map(s => [s.id, s])), draftOf(d));
  return error ? jumpWords(error.problem, error.server) : '';
}

export async function testServer(d: Card) {
  const text = routeError(d);
  if (text) { d.test = { state: 'bad', text }; return showError(); }
  d.test = { state: 'run' };
  const test = d.test;
  const r = await backend.sshTest(draftOf(d));
  // Selecting a different route invalidates a test still in flight.
  if (d.test === test) d.test = { state: r.ok ? 'ok' : 'bad', text: r.text };
}
export async function chooseKeyFile(d: Card) {
  const f = await backend.pickKeyFile();
  if (f) { d.keyMode = 'file'; d.keyFile = f; }
}
export function passHint(d: Card) {
  if (!d.pass && !d.hasPass) return tr('Если ключ уже на сервере, пароль не нужен');
  if (d.noStore) return tr('В системе нет хранилища паролей');
  if (!d.install) return tr('Вход только по паролю. Он хранится в системном хранилище');
  return tr(d.hasPass ? 'Войдём как {u} один раз, добавим ключ и удалим пароль' : 'Войдём как {u} один раз и добавим ключ. Пароль не сохраняем', { u: d.defUser });
}

/** Only an explicit key installation needs SSH on save. Never store its one-time password. */
async function installKey(d: Card, keepPassword: boolean) {
  d.test = { state: 'run', text: tr('Добавляем ключ…') };
  try {
    await backend.sshInstallKey(draftOf(d));
    return 'installed';
  } catch (e) {
    if (!dlgOf(d)) return 'cancel';
    const reason = isBackendError(e) ? e.title : String(e);
    const text = keepPassword
      ? tr('Сохранить сервер с прежним паролем?')
      : tr('Сохранить сервер для входа по ключу? Пароль не сохранится.');
    return await confirmBox(reason, text, 'Сохранить') ? 'skip' : 'cancel';
  } finally {
    d.test = null;
  }
}

/**
 * The card scrolls: an error below or above the fold would leave Save looking dead. Brings the first
 * one into view and puts the cursor in its field.
 */
function showError() {
  nextTick(() => {
    const el = document.querySelector<HTMLElement>('.dlg .err, .dlg .fld-err, .dlg [data-err]');
    if (!el) return;
    el.scrollIntoView({ block: 'center', behavior: 'smooth' });
    if (el instanceof HTMLInputElement) el.focus({ preventScroll: true });
  });
}

export async function saveServer(d: Card) {
  if (d.busy) return;
  d.busy = true;
  try {
    await save(d);
  } finally {
    d.busy = false;
  }
}

async function save(d: Card) {
  const errs: Record<string, string> = {};
  d.code = d.code.trim(); d.host = d.host.trim();
  if (!/^[a-z0-9][a-z0-9-]*$/i.test(d.code)) errs.code = tr('Латиница, цифры и дефис');
  else if (servers.some(s => s.code === d.code && s.id !== d.id)) errs.code = tr('Такое имя уже есть');
  if (!d.host) errs.host = tr('Нужен адрес');
  if (!(d.port > 0 && d.port < 65536)) errs.port = tr('Порт от 1 до 65535');
  const route = routeError(d);
  if (route) errs.route = route;
  d.users = d.users.filter((u: { name: string }) => u.name.trim());
  if (!d.users.length) errs.users = tr('Нужен хотя бы один пользователь');
  d.errs = errs;
  if (Object.keys(errs).length) return showError();
  if (!d.users.some((u: { name: string }) => u.name === d.defUser)) d.defUser = d.users[0].name;

  const was = srvBy(d.id);
  // The keychain keeps the password of the default user: another default user needs its own.
  const wasUser = was?.defaultUser ?? '';
  if (was?.authPass && !d.pass && wasUser !== d.defUser) {
    d.errs = { pass: tr('Нужен пароль для {u}', { u: d.defUser }) };
    return showError();
  }
  const keepPassword = !!was?.authPass && wasUser === d.defUser;
  let authPass = !d.install && (!!d.pass || keepPassword);
  if (d.install && (d.pass || keepPassword)) {
    const result = await installKey(d, keepPassword);
    if (result === 'cancel' || !dlgOf(d)) return;
    authPass = result === 'skip' && keepPassword;
  }
  const fields: Omit<Server, 'id'> = {
    code: d.code, group: d.group.trim() || tr('Без группы'), description: d.desc.trim(), host: d.host, port: +d.port,
    users: d.users.map((u: { name: string; key: string }) => ({ name: u.name.trim(), key: u.key })),
    defaultUser: d.defUser, keyMode: d.keyMode, keyFile: d.keyFile, authPass,
    startDir: d.startDir.trim(), keepalive: Math.max(0, +d.keepalive || 0), jumpServerId: d.jumpServerId ?? null,
  };
  const id: ServerId = was?.id ?? newServerId();
  const changedRoute = was && ((was.jumpServerId ?? null) !== fields.jumpServerId || was.host !== fields.host || was.port !== fields.port || was.defaultUser !== fields.defaultUser);
  // A password-only server keeps its password in the OS keychain; key login drops it. The keychain
  // goes first: if it fails, the list stays as it was and the card stays open with the error.
  if (authPass && !d.install && d.pass) {
    try {
      await backend.secretSet(id, d.defUser, d.pass);
    } catch (e) {
      d.errs = { pass: isBackendError(e) ? e.title : String(e) };
      return showError();
    }
  }
  // Never announce or keep a new route locally if the core rejected the save. The old address
  // keeps its known_hosts record: the file is shared with ssh, git and other cards.
  const previous = was && { ...was, jumpServerId: was.jumpServerId ?? null };
  if (was) Object.assign(was, fields);
  else servers.push({ id, ...fields });
  try {
    await saveServers();
  } catch {
    if (was) Object.assign(was, previous);
    else {
      const index = servers.findIndex(s => s.id === id);
      if (index >= 0) servers.splice(index, 1);
    }
    toast('Не удалось сохранить список серверов', 'bad');
    return;
  }
  if (previous?.authPass && (!authPass || wasUser !== d.defUser)) await backend.secretDelete(id, wasUser).catch(() => undefined);
  d.pass = '';
  if (was) toast(tr('{c} сохранён', { c: d.code }), 'ok');
  else toast(tr('{c} добавлен в {g}', { c: d.code, g: fields.group }), 'ok', { label: 'Открыть', run: () => { const i = paneFor(id); ui.focus = i; setSource(i, id); } });
  if (changedRoute) warnRouteChange([id]);
  closeDlg(true, dlgOf(d));
}

/** Existing sessions keep running. A new request must not silently reuse their old route. */
export function warnRouteChange(ids: ServerId[]) {
  if (!ids.length) return;
  const affected = new Set([...ids, ...jumpDependents(servers, ids).map(s => s.id)]);
  const active = new Set(Object.entries(sessions).filter(([, state]) => state !== 'bad').map(([key]) => key.split('|')[0]));
  const names = servers.filter(s => affected.has(s.id) && (active.has(s.id) || transfersOn(s.id, true))).map(s => s.code);
  if (names.length) toast(tr('Чтобы применить новый маршрут, переподключитесь: {servers}', { servers: names.join(', ') }), 'info', null, 8000);
}

/** Check the entire deletion batch before disconnecting anything or removing credentials. */
export function canDropServers(ids: ServerId[], list: Server[] = servers) {
  if (!ids.length) return true;
  const used = jumpDependents(list, ids);
  if (!used.length) return true;
  void ask('confirm', {
    title: tr('Нельзя удалить промежуточный сервер'),
    text: tr('Сначала измените маршрут для серверов: {servers}', { servers: used.map(s => s.code).join(', ') }),
    info: true, ok: tr('Закрыть'),
  });
  return false;
}

export async function deleteServer(id: ServerId) {
  const s = srvBy(id);
  if (!s || !canDropServers([id])) return;
  const n = transfersOn(id);
  const ok = n
    ? await confirmBox(tr('У {c} идут передачи: {n}', { c: s.code, n }), 'Сервер удалится из списка, а передачи отменятся. На самом сервере ничего не изменится.', 'Отменить передачи', true)
    : await confirmBox(tr('Удалить {c} из списка?', { c: s.code }), 'На самом сервере ничего не изменится.', 'Удалить', true);
  if (!ok) return;
  await dropServer(id);
  await saveServers();
  toast(tr('{c} удалён из списка', { c: s.code }), 'ok');
}
/** Removes the server from the list and everything that points to it. The caller saves the list. */
export async function dropServer(id: ServerId) {
  const k = servers.findIndex(s => s.id === id);
  if (k < 0) return;
  // A server out of the list takes its transfers along: nothing could resume them.
  await backend.transferDetach(id, undefined, true).catch(() => undefined);
  await backend.sshDisconnect(id).catch(() => undefined);
  const s = servers[k];
  if (s.authPass) await backend.secretDelete(id, s.defaultUser).catch(() => undefined);
  servers.splice(k, 1);
  for (const key of Object.keys(sessions)) if (key.startsWith(id + '|')) delete sessions[key];
  panes.forEach((p, i) => { if (p.src === id) setSource(i, 'local'); });
  for (const t of terms) if (t.src === id) t.dead = true;
  const r = recent.indexOf(id);
  if (r >= 0) recent.splice(r, 1);
}
/* ---------- Groups ---------- */
export async function moveToNewGroup(id: ServerId) {
  const name = await nameBox('Новая группа', '', 'Перенести');
  if (name) moveServer(id, name);
}
/** An empty group: it waits for servers dragged, moved or imported into it. */
export async function newGroup() {
  const name = await nameBox('Новая группа', '', 'Создать');
  if (name) addGroup(name);
}
export async function renameGroupAsk(name: string) {
  const to = await nameBox('Переименовать группу', name, 'Переименовать', 'Если такая группа уже есть, они объединятся.');
  if (to) renameGroup(name, to);
}
/** Asks what to do with the servers: the safe answer (Enter) moves them out, the other one deletes them too. */
export async function deleteGroup(name: string) {
  const list = servers.filter(s => s.group === name);
  if (!list.length) {
    // An empty group has nothing to lose: it goes at once.
    if (!emptyGroups.delete(name)) return;
    delete ui.closed[name];
    await saveServers();
    void moveAiMode(name, null);
    toast(tr('Группа «{g}» удалена', { g: name }), 'ok');
    return;
  }
  const into = tr('Без группы'), n = trn(list.length, 'сервер|сервера|серверов');
  const busy = list.reduce((a, s) => a + transfersOn(s.id), 0);
  const tail = ' ' + tr('На самих серверах ничего не изменится.') + (busy ? ' ' + tr('С удалением отменятся передачи: {n}.', { n: busy }) : '');
  const r = name === into
    ? ((await confirmBox(tr('Удалить «{g}» вместе с серверами?', { g: name }), tr('В ней {n}.', { n }) + tail, 'Удалить', true)) ? 'alt' : null)
    : await choiceBox(tr('Удалить группу «{g}»?', { g: name }), tr('В ней {n}. Их можно перенести в «{g}» или удалить вместе с группой.', { n, g: into }) + tail, 'Перенести', tr('Удалить с серверами'), true);
  if (!r) return;
  if (r === 'ok') { for (const s of list) s.group = into; delete ui.closed[into]; } // the moved servers stay in sight
  else {
    if (!canDropServers(list.map(s => s.id))) return;
    for (const s of list) await dropServer(s.id);
  }
  delete ui.closed[name];
  await saveServers();
  // A group made later under this name starts hidden again.
  void moveAiMode(name, null);
  toast(r === 'ok' ? tr('Группа «{g}» удалена, серверы перенесены в «{t}»', { g: name, t: into }) : tr('Группа «{g}» удалена вместе с серверами', { g: name }), 'ok');
}

export function deleteFromCard(d: Card) {
  // Keep the draft under the explanation when this server cannot be deleted.
  if (!d.id || !canDropServers([d.id])) return;
  closeDlg(null);
  deleteServer(d.id);
}
