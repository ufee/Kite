<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue';
import { backend, type AiMode, type AiPolicy } from '../backend';
import { tr } from '../i18n';
import { settings } from '../state/prefs';
import { toast } from '../state/overlay';
import { groupNames } from '../state/servers';
import { copyText } from '../util/format';
import Icon from './Icon.vue';

// The "AI agents" part of the settings: on or off, and what agents may do in each group.
const policy = reactive<AiPolicy>({ enabled: false, confirm: true, groups: {} });
const loaded = ref(false);
const cli = ref<string | null>(null);
const MODES: [AiMode, string][] = [
  ['hidden', 'Скрыта'], ['list', 'Только список'], ['ask', 'Спрашивать'], ['ask30', 'Спрашивать, можно на 30 минут'], ['trusted', 'Без вопросов'],
];
onMounted(async () => {
  const [p, path] = await Promise.all([backend.aiPolicyGet().catch(() => null), backend.aiCliPath().catch(() => null)]);
  if (p) Object.assign(policy, p);
  cli.value = path;
  loaded.value = true;
});
const modeOf = (g: string): AiMode => policy.groups[g] ?? 'hidden';
async function save() {
  // Hidden is the default: the file keeps only the groups that are shown.
  const groups = Object.fromEntries(Object.entries(policy.groups).filter(([, m]) => m !== 'hidden'));
  try { await backend.aiPolicySet({ enabled: policy.enabled, confirm: policy.confirm, groups }); } catch { toast('Не удалось сохранить настройки агентов', 'bad'); }
}
function setMode(g: string, m: AiMode) { policy.groups[g] = m; void save(); }
// Groups where commands run without the dialog: trusted ones, and the asking ones while confirming is off.
const trusted = computed(() => groupNames().some(g => modeOf(g) === 'trusted' || (!policy.confirm && modeOf(g).startsWith('ask'))));
const quote = (p: string) => (/[\s"']/.test(p) ? `"${p}"` : p);
const setup = computed(() => (cli.value ? [
  { label: 'Claude Code, MCP', cmd: `claude mcp add kite -- ${quote(cli.value)} mcp` },
  { label: 'Claude Code, скилл', cmd: `${quote(cli.value)} skill --install` },
] : []));
async function copy(cmd: string) { await copyText(cmd); toast('Скопировано', 'ok', null, 1800); }
</script>

<template>
  <div>
    <h3 class="h3">{{ tr('ИИ-агенты') }}</h3>
    <div style="display:flex;flex-direction:column;gap:10px">
      <label class="chk"><input v-model="policy.enabled" type="checkbox" class="cb" :disabled="!loaded" @change="save">{{ tr('Пускать ИИ-агентов к серверам') }}</label>
      <div class="faint" style="font-size:12px;margin:-6px 0 0 24px">{{ tr('Claude Code, Codex, Cursor на этом ПК — через kite-cli. Ключи и пароли агенту не передаются.') }}</div>
    </div>
    <template v-if="policy.enabled">
      <div v-if="!settings.strictHost" class="note bad" style="margin-top:12px"><Icon n="warn" /><div style="font-size:12px">{{ tr('Проверка ключей хостов выключена: команды агентов отклоняются.') }}</div></div>
      <div style="display:flex;flex-direction:column;gap:10px;margin-top:12px">
        <label class="chk"><input v-model="policy.confirm" type="checkbox" class="cb" @change="save">{{ tr('Спрашивать подтверждение') }}</label>
        <div class="faint" style="font-size:12px;margin:-6px 0 0 24px">{{ tr('Выключено — в группах «Спрашивать» агент сам выполняет команды и добавляет серверы.') }}</div>
      </div>
      <div class="set-grid" style="margin-top:12px">
        <template v-for="g in groupNames()" :key="g">
          <span class="muted ell" :title="g">{{ g || tr('Без группы') }}</span>
          <div><select class="fld" style="width:260px" :value="modeOf(g)" @change="setMode(g, ($event.target as HTMLSelectElement).value as AiMode)">
            <option v-for="[m, label] in MODES" :key="m" :value="m">{{ tr(label) }}</option>
          </select></div>
        </template>
      </div>
      <div v-if="!groupNames().length" class="faint" style="font-size:12px;margin-top:8px">{{ tr('Групп пока нет: агенты увидят серверы, когда появятся группы.') }}</div>
      <div v-if="trusted" class="note bad" style="margin-top:12px"><Icon n="warn" /><div style="font-size:12px">{{ tr('Без подтверждения агент выполняет любые команды сам. Открывайте так только серверы, где ошибка агента не страшна.') }}</div></div>
      <div v-if="setup.length" style="display:flex;flex-direction:column;gap:8px;margin-top:14px">
        <span class="lbl" style="margin:0">{{ tr('Подключить агента') }}</span>
        <div v-for="s in setup" :key="s.cmd" class="ai-setup">
          <span class="faint" style="font-size:12px;width:130px;flex:none">{{ tr(s.label) }}</span>
          <code class="fp ell" style="flex:1;word-break:normal" :title="s.cmd">{{ s.cmd }}</code>
          <button class="ibtn" :title="tr('Копировать')" @click="copy(s.cmd)"><Icon n="copy" s="s" /></button>
        </div>
      </div>
      <div v-else-if="loaded" class="faint" style="font-size:12px;margin-top:14px">{{ tr('kite-cli не найден рядом с Kite: агента подключают по инструкции в документации.') }}</div>
    </template>
  </div>
</template>

<style scoped>
.ai-setup { display: flex; align-items: center; gap: 8px; min-width: 0; }
</style>
