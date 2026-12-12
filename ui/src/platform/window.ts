/* The frameless window (macOS: the system traffic lights over our title bar): caption buttons, close confirmation, showing the window once painted. */
import { watch } from 'vue';
import { isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { saveWindowState, StateFlags } from '@tauri-apps/plugin-window-state';
import { backend } from '../backend';
import { tr } from '../i18n';
import { confirmBox, toast } from '../state/overlay';
import { active } from '../state/queue';
import { flush } from '../state/persist';
import { settings } from '../state/prefs';
import { LOCAL_WIN } from '../util/paths';

export const inTauri = isTauri();
const win = () => getCurrentWindow();

/** What quitting would break; empty when nothing. */
export async function closeLoses(): Promise<string[]> {
  // Saves the editor made that went nowhere yet (not confirmed, or a conflict left open): their copies go with the app.
  const unsent = await backend.editUnsent().catch(() => []);
  const why: string[] = [];
  if (active.value.length) why.push(tr('Идут передачи: {n}. Они прервутся.', { n: active.value.length }));
  if (unsent.length) why.push(tr('Не загружены правки: {list}. Они пропадут.', { list: unsent.map(u => u.name).join(', ') }));
  return why;
}
async function confirmClose(): Promise<boolean> {
  const why = await closeLoses();
  if (!why.length) return true;
  // From the tray the window may be hidden: the question needs it on screen.
  if (inTauri) { await win().show(); await win().unminimize(); await win().setFocus(); }
  return !!(await confirmBox('Закрыть Kite?', why.join(' '), 'Закрыть', true));
}

/** Windows: closing the window hides Kite in the tray, quitting is in the tray icon menu. */
const toTray = () => LOCAL_WIN && settings.tray;
/** Hidden, Kite may never get a clean exit (Windows shutting down): the session and the window place are saved now. */
async function hideToTray() {
  await saveWindowState(StateFlags.ALL & ~StateFlags.VISIBLE).catch(() => undefined);
  await win().hide();
  await flush().catch(() => undefined);
}
async function closeOrHide() {
  if (toTray()) await hideToTray();
  else if (await confirmClose()) await closeNow();
}
/**
 * The session is written before the window goes: a failed write must not keep the app open.
 * `destroy` skips CloseRequested, where the window-state plugin would note "maximized", so it is saved here.
 */
async function closeNow() {
  await saveForExit();
  await win().destroy();
}
/** The session and the window place on disk, waiting 2 s at most: before closing, and before an update ends the process. */
export async function saveForExit() {
  if (!inTauri) return;
  const place = saveWindowState(StateFlags.ALL & ~StateFlags.VISIBLE).catch(() => undefined);
  await Promise.race([Promise.all([flush().catch(() => undefined), place]), new Promise(r => setTimeout(r, 2000))]);
}

export async function windowBtn(kind: 'min' | 'max' | 'close') {
  if (!inTauri) {
    // In a plain browser tab (UI development) there is no window to drive.
    if (kind === 'close' && !(await confirmClose())) return;
    toast(kind === 'close' ? 'В браузере окно не закрывается' : kind === 'min' ? 'В браузере окно не сворачивается' : 'В браузере окно и так во всю вкладку', 'info', null, 2000);
    return;
  }
  if (kind === 'min') await win().minimize();
  else if (kind === 'max') await win().toggleMaximize();
  else await closeOrHide();
}

export async function initWindow() {
  if (!inTauri) return;
  // Alt+F4 and the taskbar close do what the caption button does.
  await win().onCloseRequested(async e => {
    e.preventDefault();
    await closeOrHide();
  });
  // Quit from the tray menu: the same question as a close without the tray.
  await listen('tray-quit', async () => { if (await confirmClose()) await closeNow(); });
  watch(() => [settings.tray, settings.lang], () => {
    backend.traySet(toTray(), tr('Открыть Kite'), tr('Запускать при старте'), tr('Выход')).catch(() => undefined);
  }, { immediate: true });
  // Started at sign-in: Kite waits in the tray. Without the tray there would be no way back, so the window shows.
  if (toTray() && (await backend.autostarted().catch(() => false))) return;
  // The window starts hidden: it appears after the first paint, without a white flash.
  // WebKitGTK does not paint a hidden window, so animation frames never come there.
  const show = () => { win().show(); win().setFocus(); };
  if (LOCAL_WIN) requestAnimationFrame(() => requestAnimationFrame(show));
  else show();
}
