<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue';
import { backend, type AiMode, type TunnelMode, type AiPolicy } from '../backend';
import { tr } from '../i18n';
import { settings } from '../state/prefs';
import { toast } from '../state/overlay';
import { groupNames } from '../state/servers';
import { copyText } from '../util/format';
import Icon from './Icon.vue';

// The "AI agents" part of the settings: on or off, and what agents may do in each group.
const policy = reactive<AiPolicy>({ enabled: false, confirm: true, groups: {}, tunnels: {} });
const tunnelTab = ref(false);
const blocked = (g: string) => ['hidden', 'list'].includes(modeOf(g));
const always = computed(() => groupNames().some(g => !blocked(g) && policy.tunnels[g] === 'allow'));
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
  const tunnels = Object.fromEntries(Object.entries(policy.tunnels).filter(([g, m]) => !blocked(g) && m !== 'deny'));
  try { await backend.aiPolicySet({ enabled: policy.enabled, confirm: policy.confirm, groups, tunnels }); } catch { toast('Не удалось сохранить настройки агентов', 'bad'); }
}
function setMode(g: string, m: AiMode) { policy.groups[g] = m; if (blocked(g)) delete policy.tunnels[g]; void save(); }
function setTunnel(g: string, m: TunnelMode) { policy.tunnels[g] = m; void save(); }
// Groups where commands run without the dialog: trusted ones, and the asking ones while confirming is off.
const trusted = computed(() => groupNames().some(g => modeOf(g) === 'trusted' || (!policy.confirm && modeOf(g).startsWith('ask'))));
const quote = (p: string) => (/[\s"']/.test(p) ? `"${p}"` : p);
// Agents differ in how they take an MCP server and a skill: the person picks theirs, the commands follow.
type Agent = 'claude' | 'codex' | 'cursor' | 'gemini' | 'vscode' | 'other';
const AGENTS: [Agent, string][] = [
  ['claude', 'Claude Code'], ['codex', 'Codex'], ['cursor', 'Cursor'], ['gemini', 'Gemini CLI'], ['vscode', 'VS Code (Copilot)'], ['other', 'Другой агент'],
];
const AGENT_KEY = 'kite.aiAgent';
const agent = ref<Agent>((AGENTS.some(([a]) => a === localStorage.getItem(AGENT_KEY)) ? localStorage.getItem(AGENT_KEY) : 'claude') as Agent);
function pickAgent(a: Agent) { agent.value = a; localStorage.setItem(AGENT_KEY, a); }
const NOTES: Partial<Record<Agent, string>> = {
  cursor: 'Запись — в ~/.cursor/mcp.json, внутрь mcpServers, если файл уже есть.',
  vscode: 'Запись — в настройки MCP пользователя (команда «MCP: Open User Configuration»), внутрь servers.',
  other: 'Агенту с MCP — такую запись в его настройки. Скилл из ~/.agents/skills читают Codex, Cursor, Gemini CLI, OpenCode. Агенту без того и другого: kite-cli skill печатает инструкцию.',
};
const setup = computed(() => {
  if (!cli.value) return [];
  const exe = quote(cli.value);
  const servers = JSON.stringify({ mcpServers: { kite: { command: cli.value, args: ['mcp'] } } });
  const shared = { label: 'Скилл', cmd: `${exe} skill --install agents` };
  switch (agent.value) {
    case 'claude': return [{ label: 'MCP', cmd: `claude mcp add -s user kite -- ${exe} mcp` }, { label: 'Скилл', cmd: `${exe} skill --install claude` }];
    case 'codex': return [{ label: 'MCP', cmd: `codex mcp add kite -- ${exe} mcp` }, shared];
    case 'gemini': return [{ label: 'MCP', cmd: `gemini mcp add -s user kite ${exe} mcp` }, shared];
    case 'cursor': return [{ label: 'MCP, mcp.json', cmd: servers }, shared];
    case 'vscode': return [{ label: 'MCP, mcp.json', cmd: JSON.stringify({ servers: { kite: { type: 'stdio', command: cli.value, args: ['mcp'] } } }) }];
    default: return [{ label: 'MCP', cmd: servers }, shared];
  }
});
async function copy(cmd: string) { await copyText(cmd); toast('Скопировано', 'ok', null, 1800); }
</script>

<template>
  <div>
    <h3 class="h3">{{ tr('ИИ-агенты') }}</h3>
    <div style="display:flex;flex-direction:column;gap:10px">
      <label class="chk"><input v-model="policy.enabled" type="checkbox" class="cb" :disabled="!loaded" @change="save">{{ tr('Разрешить подключение ИИ-агентов') }}</label>
      <div class="faint" style="font-size:12px;margin:-6px 0 0 24px">{{ tr('Claude Code, Codex, Cursor, Gemini CLI и другие агенты на этом ПК — через kite-cli. Ключи и пароли агенту не передаются.') }}</div>
    </div>
    <template v-if="policy.enabled">
      <div v-if="!settings.strictHost" class="note bad" style="margin-top:12px"><Icon n="warn" /><div style="font-size:12px">{{ tr('Проверка ключей хостов выключена: команды агентов отклоняются.') }}</div></div>
      <div class="seg" style="margin-top:12px"><button :class="{ on: !tunnelTab }" @click="tunnelTab = false">{{ tr('Команды и серверы') }}</button><button :class="{ on: tunnelTab }" @click="tunnelTab = true">{{ tr('Туннели') }}</button></div>
      <template v-if="tunnelTab">
        <p class="hint">{{ tr('По умолчанию туннели запрещены. Разрешения на команды не действуют на туннели.') }}</p>
        <div class="set-grid" style="margin-top:12px">
          <template v-for="g in groupNames()" :key="g">
            <span class="muted ell" :title="g">{{ g || tr('Без группы') }}</span>
            <select class="fld" :aria-label="g" :disabled="blocked(g)" :value="blocked(g) ? 'deny' : policy.tunnels[g] ?? 'deny'" @change="setTunnel(g, ($event.target as HTMLSelectElement).value as TunnelMode)">
              <option value="deny">{{ tr('Запрещено') }}</option><option value="ask">{{ tr('Спрашивать') }}</option><option value="allow">{{ tr('Всегда разрешать') }}</option>
            </select>
          </template>
        </div>
        <p class="hint">{{ tr('В группах «Скрыта» и «Только список» открыть туннель нельзя.') }}</p>
        <div v-if="always" class="note bad" style="font-size:12px"><Icon n="warn" /><span>{{ tr('Без подтверждения агент сможет открыть доступ к любому адресу и порту, доступному с SSH-сервера.') }}</span></div>
      </template>
      <template v-else>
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
      </template>
      <div v-if="setup.length" style="display:flex;flex-direction:column;gap:8px;margin-top:14px">
        <div class="ai-setup">
          <span class="lbl" style="margin:0;width:130px;flex:none">{{ tr('Подключить агента') }}</span>
          <select class="fld" style="width:260px" :value="agent" @change="pickAgent(($event.target as HTMLSelectElement).value as Agent)">
            <option v-for="[a, label] in AGENTS" :key="a" :value="a">{{ tr(label) }}</option>
          </select>
        </div>
        <div v-for="s in setup" :key="s.cmd" class="ai-setup">
          <span class="faint" style="font-size:12px;width:130px;flex:none">{{ tr(s.label) }}</span>
          <code class="fp ell" style="flex:1;word-break:normal" :title="s.cmd">{{ s.cmd }}</code>
          <button class="ibtn" :title="tr('Копировать')" @click="copy(s.cmd)"><Icon n="copy" s="s" /></button>
        </div>
        <div class="faint" style="font-size:12px">{{ tr(NOTES[agent] ?? 'Хватит одного: MCP или скилла. Скилл меньше занимает контекст агента.') }}</div>
      </div>
      <div v-else-if="loaded" class="faint" style="font-size:12px;margin-top:14px">{{ tr('kite-cli не найден рядом с Kite: агента подключают по инструкции в документации.') }}</div>
    </template>
  </div>
</template>

<style scoped>
.hint { margin: 12px 0; }
.fld:disabled { opacity: 1; cursor: default; color: var(--tx); -webkit-text-fill-color: currentColor; background-image: none; }
.ai-setup { display: flex; align-items: center; gap: 8px; min-width: 0; }
</style>
