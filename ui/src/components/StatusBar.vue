<script setup lang="ts">
import { computed } from 'vue';
import { tr } from '../i18n';
import { copyText, fmtSpeed } from '../util/format';
import { LOCAL_MAC, LOCAL_WIN } from '../util/paths';
import { ui } from '../state/prefs';
import { toast } from '../state/overlay';
import { toggleLog } from '../state/log';
import { getUpdate, short, upd } from '../state/update';
import { idleInfo } from '../state/panes';
import { active, pauseAll, qErr, qStat, queue, routeLabel } from '../state/queue';
import { activeTunnels, openTunnels } from '../state/tunnels';
import { aiRunning, aiStopAll } from '../state/ai';
import Icon from './Icon.vue';
import Wave from './Wave.vue';
import LogWin from './LogWin.vue';
import QueueWin from './QueueWin.vue';

// v26.11.0 shows as v26.11; a build not from the tag adds its commit: v26.11 · a1b2c3d.
const VERSION = __APP_VERSION__, SHORT = 'v' + VERSION.replace(/\.0$/, '') + (__APP_COMMIT__ ? ' · ' + __APP_COMMIT__ : '');
async function copyVersion() {
  await copyText(`Kite v${VERSION}${__APP_COMMIT__ ? ' (' + __APP_COMMIT__ + ')' : ''} · ${LOCAL_WIN ? 'Windows x64' : LOCAL_MAC ? 'macOS arm64' : 'Linux x64'}`);
  toast('Версия скопирована', 'ok', null, 1800);
}
// Agent commands in flight: the full list in the tooltip, one click stops them all.
const aiTitle = computed(() => aiRunning.value.map(r => `${r.agent} · ${r.user}@${r.server}: ${r.command}`).join('\n') + '\n\n' + tr('Остановить все'));
</script>

<template>
  <footer class="status">
    <template v-if="qStat">
      <Icon n="arrows" s="s" class="faint" />
      <span class="ell" style="max-width:240px">{{ qStat.cur.tname }}</span>
      <span class="faint ell" style="max-width:240px">{{ routeLabel(qStat.cur) }}</span>
      <div class="bar" :class="{ paused: qStat.paused }"><i :style="{ width: qStat.pct + '%' }"></i></div>
      <span class="muted" style="font-variant-numeric:tabular-nums">{{ Math.floor(qStat.pct) }}%</span>
      <span class="faint" style="font-variant-numeric:tabular-nums;white-space:nowrap">{{ qStat.paused ? tr('пауза') : fmtSpeed(qStat.speed) }}</span>
      <button class="ibtn" :title="tr(qStat.paused ? 'Продолжить все' : 'Приостановить все')" @click="pauseAll"><Icon :n="qStat.paused ? 'play' : 'pause'" s="s" /></button>
    </template>
    <span v-else class="faint ell">{{ idleInfo() }}</span>
    <div class="grow"></div>
    <button v-if="activeTunnels.length" class="textbtn" @click="openTunnels()"><Icon n="link" s="s" />{{ tr('Туннели: {n}', { n: activeTunnels.length }) }}</button>
    <button v-if="aiRunning.length" class="textbtn" style="color:var(--warn)" :title="aiTitle" @click="aiStopAll"><Icon n="x" s="s" />{{ tr('Агент: {n}', { n: aiRunning.length }) }}</button>
    <button v-if="qErr.length" class="textbtn" style="color:var(--bad)" @click="ui.queueOpen = !ui.queueOpen"><Icon n="warn" s="s" />{{ tr('Ошибок: {n}', { n: qErr.length }) }}</button>
    <button v-if="queue.length" class="textbtn" :class="{ on: ui.queueOpen }" :title="tr('Очередь передач')" @click="ui.queueOpen = !ui.queueOpen">{{ tr('Очередь') }}<span class="faint">{{ active.length }}</span></button>
    <button class="textbtn dbg-btn" :class="{ on: ui.logOpen, alert: ui.logErr }" :title="tr(ui.logErr ? 'Есть новые ошибки' : 'Журнал операций')" @click="toggleLog"><Wave />{{ tr('Отладка') }}</button>
    <span v-if="upd.state === 'loading'" class="textbtn upd-btn" style="cursor:default">{{ tr('Обновление') }}<span v-if="upd.pct != null" class="faint" style="font-variant-numeric:tabular-nums">{{ upd.pct }}%</span></span>
    <button v-else-if="upd.found" class="textbtn upd-btn" :title="tr(upd.found.install ? 'Установить и перезапустить Kite' : 'Открыть страницу выпуска')" @click="getUpdate"><Icon n="download" s="s" />{{ short(upd.found.version) }}</button>
    <button class="textbtn ver-btn" :title="'Kite v' + VERSION + ' · ' + tr('скопировать')" @click="copyVersion">{{ SHORT }}</button>

    <LogWin v-if="ui.logOpen" />
    <QueueWin v-if="ui.queueOpen" />
  </footer>
</template>
