<script setup lang="ts">
import { nextTick, ref, watch } from 'vue';
import { closeDlg, dlg } from '../state/overlay';
import ConfirmDlg from './dialogs/ConfirmDlg.vue';
import ConflictDlg from './dialogs/ConflictDlg.vue';
import HostKeyDlg from './dialogs/HostKeyDlg.vue';
import ServerDlg from './dialogs/ServerDlg.vue';
import ImportDlg from './dialogs/ImportDlg.vue';
import ChmodDlg from './dialogs/ChmodDlg.vue';
import SettingsDlg from './dialogs/SettingsDlg.vue';
import DestDlg from './dialogs/DestDlg.vue';
import FileDlg from './dialogs/FileDlg.vue';
import KeysDlg from './dialogs/KeysDlg.vue';
import PassphraseDlg from './dialogs/PassphraseDlg.vue';
import NameDlg from './dialogs/NameDlg.vue';
import TunnelsDlg from './dialogs/TunnelsDlg.vue';
import TunnelFormDlg from './dialogs/TunnelFormDlg.vue';
import AiAskDlg from './dialogs/AiAskDlg.vue';

// A click on the backdrop closes only the dialogs that hold nothing to lose.
const LIGHT = ['tunnels', 'confirm', 'keys', 'chmod', 'settings', 'dest', 'file', 'name'];
const VIEWS = {
  tunnels: TunnelsDlg, tunnelForm: TunnelFormDlg,
  confirm: ConfirmDlg, conflict: ConflictDlg, hostkey: HostKeyDlg, server: ServerDlg, import: ImportDlg, chmod: ChmodDlg,
  settings: SettingsDlg, dest: DestDlg, file: FileDlg, keys: KeysDlg, passphrase: PassphraseDlg, name: NameDlg, agent: AiAskDlg,
};

// The focus moves into a new dialog, so Enter answers it instead of reaching the terminal or the list behind,
// and goes back where it was (the terminal, a field) once the last dialog closes.
const scrim = ref<HTMLElement | null>(null);
let before: HTMLElement | null = null;
watch(() => dlg.value?.id, (id, was) => {
  if (id && !was) before = document.activeElement as HTMLElement | null;
  if (id) nextTick(() => { if (scrim.value && !scrim.value.contains(document.activeElement)) scrim.value.focus({ preventScroll: true }); });
  else {
    const el = before;
    before = null;
    nextTick(() => { if (el?.isConnected && (!document.activeElement || document.activeElement === document.body)) el.focus({ preventScroll: true }); });
  }
});
</script>

<template>
  <div v-if="dlg" ref="scrim" class="scrim" tabindex="-1" @mousedown.self="LIGHT.includes(dlg.kind) && closeDlg(null)">
    <component :is="VIEWS[dlg.kind]" :key="dlg.id" :d="dlg.data" />
  </div>
</template>
