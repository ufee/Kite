/* Updates from GitHub Releases: a check on start (a setting turns it off), "Check now" in the settings, the version in the status bar. */
import { reactive } from 'vue';
import { backend, type UpdateInfo } from '../backend';
import { tr } from '../i18n';
import { closeLoses, saveForExit } from '../platform/window';
import { confirmBox, toast } from './overlay';
import { settings } from './prefs';

export const upd = reactive({
  found: null as UpdateInfo | null,
  /** The last check by hand: its result stays in the settings. */
  state: 'idle' as 'idle' | 'checking' | 'latest' | 'failed' | 'loading',
  /** Download progress, 0–100; null without a size. */
  pct: null as number | null,
});

/** The version as the status bar shows it: v26.12 for 26.12.0. */
export const short = (v: string) => 'v' + v.replace(/\.0$/, '');

export async function checkUpdate(byHand: boolean) {
  if (upd.state === 'checking' || upd.state === 'loading') return;
  upd.state = 'checking';
  try {
    upd.found = await backend.updateCheck();
    upd.state = upd.found ? 'idle' : 'latest';
    if (upd.found && !byHand) {
      toast(tr('Доступна Kite {v}', { v: short(upd.found.version) }), 'info', { label: upd.found.install ? 'Установить' : 'Скачать', run: () => void getUpdate() }, 10_000);
    }
  } catch {
    // A check on start fails quietly: offline is not an error the user has to see.
    upd.state = byHand ? 'failed' : 'idle';
  }
}

/** Installs the found version, or opens its page where this copy cannot install it. */
export async function getUpdate() {
  const u = upd.found;
  if (!u || upd.state === 'loading') return;
  if (!u.install) {
    await backend.updatePage().catch(() => toast('Не удалось открыть страницу выпуска', 'bad'));
    return;
  }
  const why = await closeLoses();
  const text = [tr('Kite скачает {v} и перезапустится.', { v: short(u.version) }), ...why].join(' ');
  if (!(await confirmBox('Обновить Kite?', text, 'Установить', why.length > 0))) return;
  upd.state = 'loading';
  upd.pct = 0;
  try {
    // The core ends the process once the installer runs: the session is on disk before that.
    await saveForExit();
    await backend.updateInstall((done, total) => { upd.pct = total ? Math.min(100, Math.floor((done / total) * 100)) : null; });
  } catch {
    upd.state = 'idle';
    toast('Не удалось обновить Kite', 'bad', { label: 'Скачать', run: () => void backend.updatePage() }, 8000);
  }
}

/** A few seconds after start: the check must not compete with restoring the session. */
export function initUpdates() {
  if (settings.updates) setTimeout(() => void checkUpdate(false), 5000);
}
