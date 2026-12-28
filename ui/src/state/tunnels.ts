import { computed, ref } from 'vue';
import { backend, type Server, type Tunnel, type TunnelStatus } from '../backend';
import { ask, toast } from './overlay';
import { saveServers, servers } from './servers';

const runs = ref<TunnelStatus[]>([]);
export const activeTunnels = computed(() => runs.value.filter(r => r.state !== 'error'));
let revision = 0;
export async function refreshTunnels() {
  const version = ++revision;
  try {
    const snapshot = await backend.tunnelList();
    if (version === revision) runs.value = snapshot;
  } catch { toast('Не удалось получить список туннелей', 'bad'); }
}
export function initTunnels() {
  backend.onTunnels(refreshTunnels);
  void refreshTunnels();
}
export function openTunnels(server = '') { return ask('tunnels', { server }); }

export interface Row { server: Server; preset: Tunnel; run?: TunnelStatus }
export const rows = computed(() => {
  const list: Row[] = [];
  for (const server of servers) {
    const current = runs.value.filter(r => r.serverId === server.id);
    for (const preset of server.tunnels ?? []) {
      list.push({ server, preset, run: current.find(r => r.presetId === preset.id) });
    }
    for (const run of current) if (!run.presetId) list.push({ server, preset: run.preset, run });
  }
  return list;
});
export const running = ({ run }: Row) => !!run && run.state !== 'error';
export async function toggle(row: Row) {
  try {
    if (running(row)) await backend.tunnelStop(row.run!.id);
    else await backend.tunnelStart(row.server.id, row.preset.id);
  } catch { toast('Не удалось изменить состояние туннеля', 'bad'); }
  await refreshTunnels();
}
export async function save(server: Server, preset: Tunnel, remove = false) {
  const previous = server.tunnels ?? [];
  const index = previous.findIndex(t => t.id === preset.id);
  const next = previous.filter(t => t.id !== preset.id);
  if (!remove) next.splice(index < 0 ? next.length : index, 0, preset);
  server.tunnels = next;
  try { await saveServers(); }
  catch { server.tunnels = previous; toast('Не удалось сохранить туннель', 'bad'); return false; }
  await refreshTunnels();
  return true;
}
