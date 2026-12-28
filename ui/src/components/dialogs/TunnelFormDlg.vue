<script setup lang="ts">
import { reactive, ref } from 'vue';
import type { Tunnel } from '../../backend';
import { tr } from '../../i18n';
import { closeDlg, dlgOf } from '../../state/overlay';
import { srvBy, servers } from '../../state/servers';
import { save } from '../../state/tunnels';
import Icon from '../Icon.vue';

const props = defineProps<{ d: Record<string, any> }>();
const d = props.d;
const busy = ref(false);
const error = ref('');
const draft = reactive(d.draft ??= { localPort: 0, remoteHost: '127.0.0.1', name: '', autoStart: false, ...d.preset });
function validHost(value: string) {
  if (!/^[a-z0-9.:-]+$/i.test(value)) return false;
  if (value.includes(':')) {
    try { return !!new URL(`http://[${value}]`).hostname; } catch { return false; }
  }
  if (/^[.0-9]+$/.test(value)) {
    const parts = value.split('.');
    return parts.length === 4 && parts.every(p => /^(0|[1-9]\d{0,2})$/.test(p) && Number(p) <= 255);
  }
  return value.length <= 253 && value.replace(/\.$/, '').split('.').every(p => /^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$/i.test(p));
}
async function submit() {
  const server = srvBy(d.server);
  if (!server || busy.value) return;
  if (!draft.name.trim() || /[\p{Cc}\p{Cf}]/u.test(draft.name) || !validHost(draft.remoteHost)) {
    error.value = tr('Проверьте название и адрес назначения'); return;
  }
  busy.value = true;
  const preset: Tunnel = { ...draft, id: d.preset?.id ?? crypto.randomUUID(), name: draft.name.trim(), type: 'local', localHost: '127.0.0.1' };
  if (await save(server, preset)) closeDlg(server.id, dlgOf(d));
  busy.value = false;
}
</script>

<template>
  <form class="dlg" @submit.prevent="submit">
    <div class="dlg-h"><span class="dlg-t">{{ tr(d.preset ? 'Изменить туннель' : 'Новый туннель') }}</span><div class="grow"></div>
      <button type="button" class="ibtn" :title="tr('Закрыть')" @click="closeDlg()"><Icon n="x" /></button>
    </div>
    <div class="dlg-b scroll">
      <label><span class="lbl">{{ tr('SSH-сервер') }}</span>
        <select v-model="d.server" required class="fld" :disabled="!!d.preset"><option v-for="s in servers" :key="s.id" :value="s.id">{{ s.code }} · {{ s.defaultUser }}@{{ s.host }}:{{ s.port }}</option></select>
      </label>
      <label><span class="lbl">{{ tr('Название') }}</span><input v-model="draft.name" class="fld" :placeholder="tr('Например, Prod Postgres')" required maxlength="96"></label>
      <div><div class="fields">
        <label><span class="lbl">{{ tr('Локальный адрес') }}</span><input class="fld mono small" disabled value="127.0.0.1"></label>
        <label><span class="lbl">{{ tr('Локальный порт') }}</span><input v-model.number="draft.localPort" class="fld mono small" type="number" min="0" max="65535" required></label>
      </div><div class="hint">{{ tr('0 — выбрать свободный порт при запуске.') }}</div></div>
      <div><div class="fields">
        <label><span class="lbl">{{ tr('Адрес назначения') }}</span><input v-model="draft.remoteHost" class="fld mono small" required></label>
        <label><span class="lbl">{{ tr('Порт назначения') }}</span><input v-model.number="draft.remotePort" class="fld mono small" type="number" required min="1" max="65535" placeholder="5432"></label>
      </div><div class="hint">{{ tr('Адрес с точки зрения SSH-сервера. 127.0.0.1 — сам сервер.') }}</div></div>
      <label class="chk"><input v-model="draft.autoStart" class="cb" type="checkbox">{{ tr('Запускать при моём подключении к серверу') }}</label>
      <div v-if="error" class="fld-err">{{ error }}</div>
    </div>
    <div class="dlg-f"><div class="grow"></div><button class="btn ghost" type="button" @click="closeDlg()">{{ tr('Отмена') }}</button><button class="btn pri" :disabled="busy">{{ tr('Сохранить') }}</button></div>
  </form>
</template>

<style scoped>
.dlg { max-width: calc(100vw - 32px); }
.fields { display: grid; grid-template-columns: minmax(0,1fr) 126px; gap: 12px; }
.hint { margin-top: 6px; }
.fld::placeholder { color: var(--tx3); opacity: 1; }
.fld.small, .fld:disabled { color: var(--tx); }
.fld:disabled { opacity: 1; -webkit-text-fill-color: currentColor; cursor: default; user-select: none; background-image: none; }
@media (max-width:680px) { .fields { grid-template-columns: minmax(0,1fr) 100px; } .dlg-b,.dlg-f { padding-inline: 16px; } }
</style>
