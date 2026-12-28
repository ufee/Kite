<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue';
import type { AiAnswer, AiAsk } from '../../backend';
import { tr, trn } from '../../i18n';
import { closeDlg, dlgOf } from '../../state/overlay';
import { aiAddServers, aiUpdateServer, reveal } from '../../state/ai';
import { fmtSize } from '../../util/format';
import Icon from '../Icon.vue';

// A request from an AI agent. It opens by itself, so Enter never answers it: the main button waits
// a second and takes a click or Ctrl+Enter. Unanswered, it declines after two minutes on screen.
const props = defineProps<{ d: Record<string, any> }>();
const LIMIT = 120;
const ready = ref(false);
const left = ref(LIMIT);
const busy = ref(false);
const shown = computed(() => reveal(props.d.command ?? ''));
const addr = (h: string, p: number) => (h?.includes(':') ? `[${h}]` : h) + ':' + p;
const host = computed(() => addr(props.d.host, props.d.port));
const exeName = computed(() => (props.d.exe ? props.d.exe.split(/[\\/]/).pop() : ''));
const moved = computed(() => props.d.kind === 'update' && (props.d.changed.includes('host') || props.d.changed.includes('port')));
const title = computed(() => tr(props.d.kind === 'tunnel' ? 'ИИ-агент просит открыть туннель' : props.d.kind === 'run' ? 'ИИ-агент просит выполнить команду' : props.d.kind === 'update' ? 'ИИ-агент просит изменить сервер' : 'ИИ-агент предлагает добавить серверы'));
const mainLabel = computed(() => props.d.kind === 'tunnel' ? tr('Открыть туннель') : props.d.kind === 'run' ? tr('Выполнить') : props.d.kind === 'update' ? tr('Изменить') : tr('Добавить {n}', { n: trn(props.d.servers.length, 'сервер|сервера|серверов') }));

const answer = (a: AiAnswer) => closeDlg(a, dlgOf(props.d));
async function main() {
  if (!ready.value || busy.value) return;
  if (props.d.kind === 'run' || props.d.kind === 'tunnel') return answer({ answer: 'run' });
  busy.value = true;
  if (props.d.kind === 'update') return answer({ answer: (await aiUpdateServer(props.d as AiAsk)) ? 'updated' : 'deny' });
  const codes = await aiAddServers(props.d.servers, props.d.group);
  answer(codes.length ? { answer: 'added', codes } : { answer: 'deny' });
}
function onKey(e: KeyboardEvent) {
  if (e.key === 'Enter' && (e.ctrlKey || e.metaKey) && !e.repeat) { e.preventDefault(); void main(); }
}
let tick = 0, arm = 0;
onMounted(() => {
  arm = window.setTimeout(() => { ready.value = true; }, 1000);
  tick = window.setInterval(() => { if (--left.value <= 0) answer({ answer: 'deny' }); }, 1000);
  window.addEventListener('keydown', onKey);
});
onUnmounted(() => { clearTimeout(arm); clearInterval(tick); window.removeEventListener('keydown', onKey); });
const clock = computed(() => `${Math.floor(left.value / 60)}:${String(left.value % 60).padStart(2, '0')}`);
</script>

<template>
  <div class="dlg w560">
    <div class="dlg-h"><Icon :n="shown.marked ? 'warn' : 'shield'" :style="{ color: shown.marked ? 'var(--bad)' : 'var(--ac)' }" />
      <span class="dlg-t">{{ title }}</span></div>
    <div class="dlg-b scroll">
      <div class="ai-who">
        <span class="muted">{{ tr('Называет себя') }}</span><span class="ell" :title="d.exe || ''"><b>{{ d.agent || '—' }}</b><span class="faint"> · {{ exeName || (d.client === 'mcp' ? 'MCP' : 'kite-cli') }}</span></span>
        <template v-if="d.kind === 'run'">
          <span class="muted">{{ tr('Сервер') }}</span><span class="ell"><b>{{ d.server }}</b><span class="faint"> · {{ d.user }}@{{ host }}</span></span>
          <span class="muted">{{ tr('Группа') }}</span><span class="ell">{{ d.group || tr('Без группы') }}</span>
        </template>
        <template v-else-if="d.kind === 'tunnel'">
          <span class="muted">{{ tr('Группа') }}</span><span>{{ d.group }}</span>
          <span class="muted">{{ tr('SSH-сервер') }}</span><span><b>{{ d.server }}</b> · <span class="mono">{{ d.user }}@{{ host }}</span></span>
          <template v-if="d.route?.length"><span class="muted">{{ tr('Через') }}</span><span class="mono">{{ d.route.join(' → ') }}</span></template>
        </template>
        <template v-else-if="d.kind === 'update'">
          <span class="muted">{{ tr('Сервер') }}</span><span class="ell"><b>{{ d.server }}</b><span class="faint"> · {{ d.group || tr('Без группы') }}</span></span>
          <template v-if="moved">
            <span class="muted">{{ tr('Адрес') }}</span><span class="ell mono" style="font-size:12px">{{ addr(d.oldHost, d.oldPort) }} → <b>{{ host }}</b></span>
          </template>
          <template v-if="d.changed.includes('user')">
            <span class="muted">{{ tr('Пользователь') }}</span><span class="ell mono" style="font-size:12px">+ <b>{{ d.user }}</b></span>
          </template>
        </template>
        <template v-else>
          <span class="muted">{{ tr('В группу') }}</span><span class="ell"><b>{{ d.group }}</b></span>
        </template>
      </div>
      <template v-if="d.kind === 'tunnel'">
        <div class="fp address">
          <div><span class="lbl">{{ tr('На этом ПК') }}</span>127.0.0.1:{{ d.tunnel.local_port || tr('авто') }}</div>
          <Icon n="right" class="muted" />
          <div><span class="lbl">{{ tr('Назначение с {server}', { server: d.server }) }}</span>{{ addr(d.tunnel.remote_host, d.tunnel.remote_port) }}</div>
        </div>
        <div class="hint">{{ !d.tunnel.local_port ? tr('Свободный порт выберет система.') + ' ' : '' }}{{ tr('К порту смогут подключаться другие программы на этом ПК.') }} {{ tr(d.client === 'mcp' ? 'Туннель закроется при завершении сеанса MCP.' : 'Туннель закроется при завершении kite-cli.') }}</div>
      </template>
      <div v-if="moved" class="faint" style="font-size:12px">{{ tr('Открытые сессии сервера закроются. Ключ нового адреса Kite проверит при первом входе.') }}</div>
      <template v-if="d.kind === 'run'">
        <pre class="code scroll ai-cmd"><template v-for="(p, i) in shown.pieces" :key="i"><span v-if="p.mark" class="ai-mark">{{ p.t }}</span><template v-else>{{ p.t }}</template></template></pre>
        <div v-if="d.stdinStream" class="faint" style="font-size:12px">{{ tr('И поток на вход команды, размер неизвестен') }}</div>
        <div v-else-if="d.stdin" class="faint" style="font-size:12px">{{ tr('И текст на вход команды: {n}', { n: fmtSize(d.stdin) }) }}</div>
        <div v-if="shown.marked" class="note bad"><Icon n="warn" /><div style="font-size:12px">{{ tr('В команде есть управляющие или невидимые символы, они показаны метками. Так команду можно замаскировать.') }}</div></div>
      </template>
      <div v-else-if="d.kind === 'add'" class="box scroll" style="max-height:240px">
        <div v-for="s in d.servers" :key="s.code" class="tbl-row" style="grid-template-columns:96px minmax(0,1fr) minmax(0,1fr)">
          <span class="mono" style="font-size:12px">{{ s.code }}</span>
          <span class="ell mono" style="font-size:12px">{{ s.defUser || s.users[0]?.name }}@{{ s.host.includes(':') ? `[${s.host}]` : s.host }}:{{ s.port }}</span>
          <span class="ell faint" :title="s.desc">{{ s.desc }}</span>
        </div>
      </div>
    </div>
    <div class="dlg-f">
      <button class="btn ghost" @click="answer({ answer: 'deny' })">{{ tr('Отклонить') }}</button>
      <span class="faint" style="font-size:12px;font-variant-numeric:tabular-nums" :title="tr('Без ответа запрос будет отклонён')">{{ clock }}</span>
      <div class="grow"></div>
      <button v-if="d.kind === 'run' && d.allow30" class="btn sec" :disabled="!ready" :title="tr('Этот сервер и пользователь, любой агент, пока Kite открыт')" @click="answer({ answer: 'allow30' })">{{ tr('Разрешить на 30 минут') }}</button>
      <button class="btn pri" :disabled="!ready || busy" :title="'Ctrl+Enter'" @click="main">{{ mainLabel }}</button>
    </div>
  </div>
</template>

<style scoped>
.address { display: flex; align-items: center; justify-content: space-between; gap: 12px; overflow-wrap: anywhere; }
.address .lbl { font-family: var(--sans); }
.address .ic { flex: none; }
.ai-who .mono { font-size: 12px; }
.ai-who { overflow-wrap: anywhere; display: grid; grid-template-columns: auto minmax(0, 1fr); gap: 6px 16px; align-items: baseline; }
.ai-cmd { max-height: 220px; white-space: pre-wrap; word-break: break-all; font-size: 12px; color: var(--tx); }
.ai-mark { padding: 0 3px; margin: 0 1px; border-radius: 3px; background: var(--badbg); color: var(--bad); font-size: 10.5px; }
</style>
