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

const draftOf = (d: Card): ServerDraft => ({
  id: d.id, code: d.code.trim(), host: d.host.trim(), port: +d.port, user: d.defUser || 'root',
  keyMode: d.keyMode, keyFile: d.keyFile, password: d.pass, authPass: !!srvBy(d.id)?.authPass,
});

export async function testServer(d: Card) {
  d.test = { state: 'run' };
  const r = await backend.sshTest(draftOf(d));
  d.test = { state: r.ok ? 'ok' : 'bad', text: r.text };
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

/**
 * Logs in with the card's password before the server is saved, so a wrong one is caught right here.
 * A host key question lands above the card in the dialog stack. Returns false if the card must stay open.
 */
async function firstLogin(d: Card): Promise<boolean> {
  d.errs = {};
  d.test = { state: 'run', text: tr(d.install ? 'Добавляем ключ…' : 'Проверяем пароль…') };
  try {
    await backend.sshFirstLogin(draftOf(d), d.install);
    return true;
  } catch (e) {
    const err = isBackendError(e) ? e : null;
    if (err?.code === 'AUTH_PASS') {
      d.errs = { pass: err.title }; d.pass = '';
      nextTick(() => document.querySelector<HTMLInputElement>('.pass-in')?.focus());
    } else if (err && err.code !== 'HOSTKEY_REJECTED') d.errs = { pass: err.title };
    return false;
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
  const login = !!d.pass || (!!was?.authPass && d.install);
  if (login && !(await firstLogin(d))) return showError();
  if (!dlgOf(d)) return; // the card was closed while logging in
  const authPass = !d.install && (!!d.pass || !!was?.authPass);
  const fields: Omit<Server, 'id'> = {
    code: d.code, group: d.group.trim() || tr('Без группы'), description: d.desc.trim(), host: d.host, port: +d.port,
    users: d.users.map((u: { name: string; key: string }) => ({ name: u.name.trim(), key: u.key })),
    defaultUser: d.defUser, keyMode: d.keyMode, keyFile: d.keyFile, authPass,
    startDir: d.startDir.trim(), keepalive: Math.max(0, +d.keepalive || 0),
  };
  const id: ServerId = was?.id ?? newServerId();
  // A password-only server keeps its password in the OS keychain; key login drops it. The keychain
  // goes first: if it fails, the list stays as it was and the card stays open with the error.
  if (authPass && d.pass) {
    try {
      await backend.secretSet(id, d.defUser, d.pass);
    } catch (e) {
      d.errs = { pass: isBackendError(e) ? e.title : String(e) };
      return showError();
    }
  }
  if (was) {
    // The old address keeps its known_hosts record: the file is shared with ssh and git, and
    // other servers may point there. The new address is checked on its own.
    Object.assign(was, fields);
    toast(tr('{c} сохранён', { c: d.code }), 'ok');
  } else {
    servers.push({ id, ...fields });
    toast(tr('{c} добавлен в {g}', { c: d.code, g: fields.group }), 'ok', { label: 'Открыть', run: () => { const i = paneFor(id); ui.focus = i; setSource(i, id); } });
  }
  if (was?.authPass && (!authPass || wasUser !== d.defUser)) await backend.secretDelete(id, wasUser).catch(() => undefined);
  d.pass = '';
  // Past the keychain the save goes through even if the card was closed meanwhile; only the card
  // itself is closed, never a dialog that opened above it.
  await saveServers();
  closeDlg(true, dlgOf(d));
}

export async function deleteServer(id: ServerId) {
  const s = srvBy(id);
  if (!s) return;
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
  else for (const s of list) await dropServer(s.id);
  delete ui.closed[name];
  await saveServers();
  // A group made later under this name starts hidden again.
  void moveAiMode(name, null);
  toast(r === 'ok' ? tr('Группа «{g}» удалена, серверы перенесены в «{t}»', { g: name, t: into }) : tr('Группа «{g}» удалена вместе с серверами', { g: name }), 'ok');
}

export function deleteFromCard(d: Card) {
  closeDlg(null);
  if (d.id) deleteServer(d.id);
}
