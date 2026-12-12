<script setup lang="ts">
import { onMounted, ref } from 'vue';
import { tr } from '../../i18n';
import { closeDlg } from '../../state/overlay';

const props = defineProps<{ d: Record<string, any> }>();
const input = ref<HTMLInputElement | null>(null);
onMounted(() => { input.value?.focus(); input.value?.select(); });
function ok() {
  const v = String(props.d.value ?? '').trim();
  if (!v) { props.d.err = tr('Нужно название'); return; }
  closeDlg(v);
}
</script>

<template>
  <div class="dlg w440">
    <div class="dlg-b" style="padding-top:24px;gap:12px">
      <div class="dlg-t">{{ d.title }}</div>
      <div v-if="d.text" class="muted">{{ d.text }}</div>
      <div>
        <input ref="input" v-model="d.value" class="fld" :class="{ err: d.err }" :placeholder="d.placeholder" spellcheck="false" @input="d.err = ''">
        <div v-if="d.err" class="fld-err">{{ d.err }}</div>
      </div>
    </div>
    <div class="dlg-f" style="border-top:0"><div class="grow"></div>
      <button class="btn ghost" @click="closeDlg(null)">{{ tr('Отмена') }}</button>
      <button class="btn pri" @click="ok">{{ d.ok }}</button>
    </div>
  </div>
</template>
