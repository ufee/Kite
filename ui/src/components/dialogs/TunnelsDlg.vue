<script setup lang="ts">
import { computed, onMounted } from 'vue';
import { tr } from '../../i18n';
import { ask, closeDlg, confirmBox, toast } from '../../state/overlay';
import { srvBy, servers } from '../../state/servers';
import { rows, running, toggle, refreshTunnels, save, type Row } from '../../state/tunnels';
import { copyText } from '../../util/format';
import Icon from '../Icon.vue';

const props = defineProps<{ d: Record<string, any> }>();
onMounted(refreshTunnels);
const shown = computed(() => rows.value.filter(r => !props.d.server || r.server.id === props.d.server));
const states = { active: 'Активен', starting: 'Запускается…', error: 'Ошибка', stopped: 'Остановлен' };
const controls = { active: 'Остановить', starting: 'Отменить запуск', error: 'Повторить запуск', stopped: 'Запустить' };
const dots = { active: 'live', starting: 'wait', error: 'bad', stopped: '' };
const state = (r: Row) => r.run?.state ?? 'stopped';
const control = (r: Row) => tr(controls[state(r)]);
const local = (r: Row) => '127.0.0.1:' + (r.run?.port || r.preset.localPort || tr('авто'));
const remote = ({ preset: t }: Row) => (t.remoteHost.includes(':') ? `[${t.remoteHost}]` : t.remoteHost) + ':' + t.remotePort;
const metadata = (r: Row) => [!props.d.server && r.server.code, tr(states[state(r)]), !r.run?.agent && r.preset.autoStart && tr('Автостарт'),
  r.run?.agent && `${tr('Временный')} · ${r.run.agent.toUpperCase()}`].filter(Boolean).join(' · ');
function problem(r: Row) {
  const e = r.run?.error ?? r.run?.channelError;
  if (!e) return '';
  if (e === 'port_busy') return tr('Порт {n} занят. Выберите другой или укажите 0.', { n: r.preset.localPort });
  if (e === 'channel_refused') return tr('Сервер отклонил последнее подключение к {host}.', { host: remote(r) });
  if (e === 'ssh_lost') return tr('Соединение SSH потеряно');
  if (e === 'channel_timeout' || e === 'ssh_timeout' || e === 'channel_stalled') return tr('Время ожидания подключения истекло');
  if (e === 'channel_failed') return tr('Соединение с сервисом прервано');
  return e;
}
async function edit(r?: Row) {
  const selected = await ask<string>('tunnelForm', { server: r?.server.id || props.d.server || servers[0]?.id, preset: r?.preset });
  if (selected && props.d.server) props.d.server = selected;
}
async function remove(r: Row) {
  if (await confirmBox('Удалить туннель?', `${r.preset.name} · ${r.server.code}`, 'Удалить', true)) await save(r.server, r.preset, true);
}
async function copy(r: Row) { await copyText(local(r)); toast('Скопировано', 'ok', null, 1800); }
</script>

<template>
  <section class="dlg w720 saved">
    <div class="dlg-h">
      <div class="topbtn grow"><span class="dlg-t">{{ tr('Туннели') }}</span>
        <select v-model="d.server" class="fld headSelect" :aria-label="tr('Сервер')">
          <option value="">{{ tr('Все серверы') }}</option><option v-for="s in servers" :key="s.id" :value="s.id">{{ s.code }}</option>
        </select>
        <button v-if="shown.length" class="ibtn add" :title="tr('Добавить туннель')" :aria-label="tr('Добавить туннель')" @click="edit()"><Icon n="plus" /></button>
      </div>
      <button class="ibtn" :title="tr('Закрыть')" @click="closeDlg()"><Icon n="x" /></button>
    </div>
    <div class="rows scroll">
      <div v-if="!shown.length" class="empty">
        <b>{{ tr('Туннелей пока нет') }}</b>
        <div class="muted">{{ tr('Откройте локальный порт для доступа к сервису через {server}', { server: srvBy(d.server)?.code || 'SSH' }) }}</div>
        <button class="btn pri" @click="edit()"><Icon n="plus" s="s" />{{ tr('Добавить туннель') }}</button>
      </div>
      <div v-for="r in shown" :key="r.run?.id ?? r.preset.id" class="trow">
        <span class="dot" :class="dots[state(r)]" :title="tr(states[state(r)])"></span>
        <div class="grow">
          <div class="meta"><b>{{ r.preset.name }}</b><span class="tag">{{ metadata(r) }}</span></div>
          <div class="addr">
            <button v-if="state(r) === 'active'" class="mono addrCopy" :title="tr('Копировать локальный адрес')" @click="copy(r)">{{ local(r) }}<Icon n="copy" s="s" /></button>
            <span v-else class="mono">{{ local(r) }}</span>
            <Icon n="right" s="s" class="faint" /><span class="mono">{{ remote(r) }}</span>
          </div>
          <div v-if="problem(r)" class="fld-err">{{ problem(r) }}</div>
        </div>
        <div class="actions">
          <button class="ibtn toggle" :data-state="dots[state(r)]" :title="control(r)" :aria-label="control(r) + ': ' + r.preset.name" @click="toggle(r)">
            <template v-if="running(r)"><Icon n="ring" s="l" class="ring" /><Icon n="stop" s="l" class="stop" /></template>
            <Icon v-else n="start" s="l" />
          </button>
          <template v-if="!r.run?.agent">
            <button class="ibtn" :title="tr(running(r) ? 'Сначала остановите туннель' : 'Изменить')" :disabled="running(r)" @click="edit(r)"><Icon n="edit" s="l" /></button>
            <button class="ibtn del" :title="tr(running(r) ? 'Сначала остановите туннель' : 'Удалить')" :disabled="running(r)" @click="remove(r)"><Icon n="trash" s="l" /></button>
          </template>
        </div>
      </div>
    </div>
  </section>
</template>

<style scoped>
:global(.scrim:has(.saved)) { width: 100vw; }
.saved { min-height: 144px; max-width: calc(100vw - 32px); }
.dlg-h { padding-right: 16px; }
.topbtn { display: flex; align-items: center; gap: 4px; flex-wrap: wrap; }
.dlg-t { margin-right: 8px; }
.headSelect { width: 172px; height: 30px; border-radius: 6px; }
.add .ic { width: 18px; height: 18px; }
.rows { padding: 0 24px; }
.empty { text-align: center; padding: 44px 12px; }
.empty .muted { margin: 6px 0 18px; }
.empty .btn { height: 30px; }
.trow { display: flex; align-items: center; padding: 14px 0; gap: 12px; min-height: 76px; overflow-wrap: anywhere; }
.trow + .trow { border-top: 1px solid var(--line2); }
b { font-weight: 600; }
.addr { display: flex; align-items: center; gap: 2px 10px; margin-top: 4px; flex-wrap: wrap; }
.addr .mono { font-size: 12px; color: var(--tx); }
.addrCopy { display: flex; align-items: center; gap: 6px; border-radius: 4px; }
.addrCopy .ic { color: var(--tx2); transition: color .12s ease-out; }
.addrCopy:hover .ic { color: var(--tx); }
.dot { align-self: flex-start; margin-top: 7px; }
.dot:not(.live,.wait,.bad) { box-shadow: inset 0 0 0 1.5px var(--tx3); }
.meta { display: flex; flex-wrap: wrap; gap: 0 8px; align-items: baseline; }
.tag { font-size: 12px; color: var(--tx2); }
.actions { display: grid; grid-template-columns: repeat(3,28px); align-items: center; gap: 2px; flex: none; }
.actions .ibtn { color: var(--tx2); }
.actions .del:hover { color: var(--bad); }
.actions .ibtn:disabled { opacity: .35; }
.toggle { display: grid; place-items: center; }
.toggle:not(:only-child) { position: relative; left: -2px; }
.toggle:only-child { grid-column: 3; }
.toggle .ic { grid-area: 1/1; transition: opacity .12s ease-out; }
.ring { color: var(--ok); }
.toggle[data-state="wait"] .ring { color: var(--warn); --arc-duration: .8s; }
@media (prefers-reduced-motion:no-preference) { .ring :deep(circle:last-child) { animation: tunnelArc var(--arc-duration,1.4s) linear infinite; } }
@keyframes tunnelArc { to { stroke-dashoffset: -54; } }
.stop { opacity: 0; color: var(--tx); }
.toggle:is(:hover,:focus-visible) .ring { opacity: 0; }
.toggle:is(:hover,:focus-visible) .stop { opacity: 1; }
@media (max-width:680px) {
  .trow { gap: 8px; }
  .dlg-h { height: auto; min-height: 56px; padding: 8px 12px; gap: 8px; }
  .headSelect { width: 120px; }
  .rows { padding: 0 16px; }
}
</style>
