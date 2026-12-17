<script setup lang="ts">
import { computed, nextTick, onUnmounted, ref } from 'vue';
import type { Server, ServerId } from '../../backend';
import { jumpWords } from '../../backend/jumpWords';
import { tr } from '../../i18n';
import { servers } from '../../state/servers';
import { collator } from '../../util/format';
import { jumpRoute } from '../../util/jumps';
import Icon from '../Icon.vue';

const props = defineProps<{ d: Record<string, any> }>();
const root = ref<HTMLElement>(), button = ref<HTMLButtonElement>(), menu = ref<HTMLElement>(), search = ref<HTMLInputElement>();
const open = ref(false), query = ref('');
const byId = computed(() => new Map(servers.map(s => [s.id, s])));
const choices = computed(() => servers.filter(s => s.id !== props.d.id).sort((a, b) => collator.compare(a.code, b.code)));
const canSearch = computed(() => choices.value.length > 7);
function route(id: ServerId | null) {
  const d = props.d, code = d.code.trim() || d.host.trim() || tr('Новый сервер');
  const { hops, error } = jumpRoute(byId.value, { id: d.id, code, jumpServerId: id });
  if (error) return { error: true, title: jumpWords(error.problem, error.server) };
  const path = hops.map(s => `${s.defaultUser}@${s.code}`);
  path.push(d.defUser ? `${d.defUser}@${code}` : code);
  return { error: false, title: path.join(' → ') };
}
const current = computed(() => route(props.d.jumpServerId));
const label = computed(() => {
  if (props.d.jumpServerId == null) return tr('Напрямую');
  const via = byId.value.get(props.d.jumpServerId);
  return via ? tr('Через {code}', { code: via.code }) : tr('Сервер не найден');
});
const options = computed(() => choices.value.map(s => ({ s, ...route(s.id) })));
const filtered = computed(() => {
  const q = query.value.trim().toLowerCase();
  return q ? options.value.filter(o => o.s.code.toLowerCase().includes(q)) : options.value;
});

function hide(focus = false) {
  open.value = false;
  window.removeEventListener('pointerdown', outside, true);
  window.removeEventListener('scroll', outside, true);
  window.removeEventListener('resize', outside);
  if (focus) button.value?.focus({ preventScroll: true });
}
function outside(e: Event) {
  if (!(e.target instanceof Node) || !root.value?.contains(e.target)) hide();
}
onUnmounted(() => hide());
async function show() {
  if (!button.value || open.value) return;
  query.value = '';
  open.value = true;
  await nextTick();
  const el = menu.value;
  if (!el || !button.value) return;
  // Fixed like Kite's other menus: the scrolling dialog must not crop the last options.
  const rect = button.value.getBoundingClientRect();
  const above = rect.top - 12, below = innerHeight - rect.bottom - 12;
  const up = below < el.offsetHeight && above > below;
  el.style.maxHeight = `${Math.min(340, up ? above : below)}px`;
  el.style.left = `${rect.left}px`;
  if (up) el.style.bottom = `${innerHeight - rect.top + 4}px`;
  else el.style.top = `${rect.bottom + 4}px`;
  const selected = el.querySelector<HTMLButtonElement>('.mi[aria-checked=true]:enabled');
  (search.value ?? selected ?? el.querySelector('button'))?.focus({ preventScroll: true });
  selected?.scrollIntoView({ block: 'nearest' });
  window.addEventListener('pointerdown', outside, true);
  window.addEventListener('scroll', outside, true);
  window.addEventListener('resize', outside);
}
function choose(s: Server | null) {
  if (props.d.busy || (s && route(s.id).error)) return;
  const id = s?.id ?? null;
  if (props.d.jumpServerId !== id) {
    props.d.jumpServerId = id;
    props.d.test = null;
  }
  hide(true);
}
function key(e: KeyboardEvent) {
  if (!open.value) return;
  if (e.key === 'Tab') { hide(true); return; }
  if (!['Escape', 'ArrowDown', 'ArrowUp', 'Enter'].includes(e.key)) return;
  e.stopPropagation();
  if (e.isComposing || (e.key === 'Enter' && e.target !== search.value)) return;
  e.preventDefault();
  if (e.key === 'Escape') { hide(true); return; }
  const items = [...menu.value!.querySelectorAll<HTMLButtonElement>('.mi:enabled')];
  const first = query.value.trim() ? 1 : 0;
  if (e.key === 'Enter') { items[first]?.click(); return; }
  const i = items.indexOf(document.activeElement as HTMLButtonElement);
  if (i < 0 && e.key === 'ArrowDown') items[first]?.focus();
  else if (i === 0 && e.key === 'ArrowUp' && search.value) search.value.focus();
  else items[(Math.max(i, 0) + (e.key === 'ArrowDown' ? 1 : -1) + items.length) % items.length]?.focus();
}
</script>

<template>
  <div ref="root" class="jump" @keydown="key">
    <label class="lbl" for="jump-pick">{{ tr('Подключение') }}</label>
    <button id="jump-pick" ref="button" class="fld ell" :class="{ err: current.error }" :title="current.title" :disabled="d.busy"
      aria-haspopup="menu" :aria-expanded="open" :aria-invalid="current.error" @click="open ? hide() : show()" @keydown.down.prevent="show" @keydown.up.prevent="show">{{ label }}</button>
    <div v-if="current.error" class="fld-err">{{ current.title }}</div>
    <div v-if="open" ref="menu" class="menu jump-menu" @mousedown.self.prevent>
      <label v-if="canSearch" class="search"><Icon n="search" s="s" /><input ref="search" v-model="query" :placeholder="tr('Поиск серверов')" spellcheck="false"></label>
      <div class="scroll" role="menu" :aria-label="tr('Подключение')">
        <button class="mi" role="menuitemradio" :aria-checked="d.jumpServerId == null" @click="choose(null)"><span class="mi-check"><Icon v-if="d.jumpServerId == null" n="check" s="s" /></span>{{ tr('Напрямую') }}</button>
        <template v-if="choices.length">
          <div class="sep"></div><div class="mi-h">{{ tr(filtered.length ? 'Через сервер' : 'Ничего не найдено') }}</div>
          <button v-for="{ s, error, title } in filtered" :key="s.id" class="mi" role="menuitemradio" :aria-checked="d.jumpServerId === s.id" :title="title" :disabled="error" @click="choose(s)">
            <span class="mi-check"><Icon v-if="d.jumpServerId === s.id" n="check" s="s" /></span><span class="mono ell"><span class="muted">{{ s.defaultUser }}@</span>{{ s.code }}</span>
          </button>
        </template>
      </div>
    </div>
  </div>
</template>

<style scoped>
.jump { min-width: 0; overflow-wrap: anywhere; }
.jump .fld { text-align: left; background-image: var(--chev); background-repeat: no-repeat; background-position: right 8px center; padding-right: 28px; }
.jump .fld[aria-expanded=true] { border-color: var(--ac); }
.jump-menu { display: flex; flex-direction: column; min-width: 0; width: 210px; max-height: 340px; box-shadow: var(--shadow), 0 0 0 1px var(--line2); }
.jump-menu .search { flex: none; margin-bottom: 6px; }
.jump-menu .mi-h { color: var(--tx2); }
.jump-menu .mi[aria-checked=true], .jump-menu .mi:focus-visible { background: var(--hover); }
.jump-menu .mi:enabled:hover { background: var(--press); }
.jump-menu .mi:disabled .muted { color: inherit; }
</style>
