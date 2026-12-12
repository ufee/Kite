<script setup lang="ts">
import { nextTick, onBeforeUnmount, ref, watch } from 'vue';
import type { ServerId } from '../backend';
import { lang, tr } from '../i18n';
import { kbd } from '../util/kbd';
import { ui } from '../state/prefs';
import { openMenu } from '../state/overlay';
import { emptyGroups, groupNames, moveGroup, moveServer, servers, sideGroups, srvBy, srvState, srvTitle, toggleGroup } from '../state/servers';
import { other, paneFor, panes, setSource } from '../state/panes';
import { curTerm, openTerm, termFor } from '../state/terms';
import { sideWidth, startSideDrag, toggleSide } from '../state/layout';
import { openServer } from '../state/serverCard';
import { openImport } from '../state/importExport';
import Icon from './Icon.vue';

const paneMarks = (id: ServerId) => panes.map((p, i) => (p.src === id ? i : -1)).filter(i => i >= 0);
/** The server being worked with: the current terminal tab's when only the terminal is shown. */
const isOn = (id: ServerId) => (ui.view === 'term' ? curTerm.value?.src === id : panes[ui.focus].src === id);

/** Ctrl+click opens the server in the other pane, or in a new tab when only the terminal is shown. */
function pickServer(id: ServerId, ev?: MouseEvent) {
  const ctrl = !!ev && (ev.ctrlKey || ev.metaKey);
  ui.search = ''; // the server is found: the full list comes back
  if (ui.view === 'term') { termFor(id, undefined, undefined, ctrl); return; }
  const base = paneFor(id), i = ctrl ? other(base) : base;
  ui.focus = i;
  setSource(i, id);
}
function termOf(id: ServerId) {
  ui.search = '';
  openTerm(id);
}
function sideKey(ev: KeyboardEvent) {
  const el = ev.target as HTMLInputElement;
  if (ev.key === 'Enter') {
    const s = sideGroups.value.flatMap(g => g.items)[0];
    if (s) { pickServer(s.id); el.blur(); }
  } else if (ev.key === 'Escape') { ui.search = ''; el.blur(); }
}

/* Groups: a "+" takes the count's place on hover, the header drags the group to a new place.
   A search filters the list, so the order means nothing while one is on: no dragging then. */
const dragFrom = ref<string | null>(null);
const dropTo = ref<{ name: string; after: boolean } | null>(null);
const grpClass = (name: string) => {
  const to = dropTo.value;
  return { dragging: dragFrom.value === name, 'drop-line': to?.name === name, 'to-after': to?.name === name && to.after };
};
function grpDragStart(name: string, ev: DragEvent) {
  if (ui.search) { ev.preventDefault(); return; }
  dragFrom.value = name;
  ev.dataTransfer?.setData('text/plain', name);
  if (ev.dataTransfer) ev.dataTransfer.effectAllowed = 'move';
}
function grpDragOver(name: string, ev: DragEvent) {
  if (!dragFrom.value || dragFrom.value === name) { dropTo.value = null; return; }
  ev.preventDefault();
  if (ev.dataTransfer) ev.dataTransfer.dropEffect = 'move';
  // Lower half of the header goes after the group, the rest of the block too. A collapsed group
  // has no block below its header, so the half is the only place "after it" can be reached.
  const head = (ev.currentTarget as HTMLElement).querySelector('.grp')!.getBoundingClientRect();
  dropTo.value = { name, after: ev.clientY > head.top + head.height / 2 };
}
function grpDrop() {
  const from = dragFrom.value, to = dropTo.value;
  grpDragEnd();
  if (!from || !to || from === to.name) return;
  // The place to put it before: the target itself, or the next group when dropped below it.
  const rest = groupNames().filter(n => n !== from);
  const before = to.after ? rest[rest.indexOf(to.name) + 1] ?? null : to.name;
  moveGroup(from, before);
}
function grpDragEnd() {
  dragFrom.value = null;
  dropTo.value = null;
}

/* Servers: dropped on another group the server moves there; dropped among the rows it also takes
   that place, which needs the manual order. In a sorted list a move to another group shows the
   group, not a line: the server lands where the sort puts it. */
type SrvDrop = { group: string; before?: ServerId | null; mark?: ServerId; after?: boolean };
const srvFrom = ref<ServerId | null>(null);
const srvTo = ref<SrvDrop | null>(null);
const srvClass = (id: ServerId) => {
  const to = srvTo.value;
  return { dragging: srvFrom.value === id, 'drop-line': to?.mark === id, 'to-after': to?.mark === id && to.after };
};
function srvDragStart(id: ServerId, ev: DragEvent) {
  if (ui.search) { ev.preventDefault(); return; }
  srvFrom.value = id;
  ev.dataTransfer?.setData('application/x-kite-server', id);
  if (ev.dataTransfer) ev.dataTransfer.effectAllowed = 'move';
}
function srvDragOver(g: (typeof sideGroups.value)[number], ev: DragEvent) {
  const from = srvBy(srvFrom.value);
  if (!from) return;
  ev.preventDefault();
  if (ev.dataTransfer) ev.dataTransfer.dropEffect = 'move';
  const same = from.group === g.name;
  if (g.closed || (!same && ui.sideSort !== 'manual')) { srvTo.value = same ? null : { group: g.name }; return; }
  const ids = g.items.map(s => s.id), el = ev.target as Element;
  const row = el.closest<HTMLElement>('.srv-wrap');
  let to: SrvDrop;
  if (row?.dataset.id) {
    const id = row.dataset.id, r = row.getBoundingClientRect(), after = ev.clientY > r.top + r.height / 2;
    to = { group: g.name, before: after ? ids[ids.indexOf(id) + 1] ?? null : id, mark: id, after };
  } else if (el.closest('.grp-head')) to = { group: g.name, before: ids[0] ?? null, mark: ids[0] };
  else to = { group: g.name, before: null, mark: ids[ids.length - 1], after: true };
  // Its own place: nothing to show, nothing to do.
  const k = ids.indexOf(from.id);
  srvTo.value = same && (to.before === from.id || to.before === (ids[k + 1] ?? null)) ? null : to;
}
function srvDrop() {
  const id = srvFrom.value, to = srvTo.value;
  srvDragEnd();
  if (id && to) moveServer(id, to.group, 'before' in to ? to.before : undefined);
}
function srvDragEnd() {
  srvFrom.value = null;
  srvTo.value = null;
}

/* One drop target per group block serves both drags. */
function wrapOver(g: (typeof sideGroups.value)[number], ev: DragEvent) {
  if (srvFrom.value) srvDragOver(g, ev); else grpDragOver(g.name, ev);
}
function wrapLeave(ev: DragEvent) {
  if ((ev.currentTarget as HTMLElement).contains(ev.relatedTarget as Node)) return;
  dropTo.value = null;
  srvTo.value = null;
}
function wrapDrop() {
  if (srvFrom.value) srvDrop(); else grpDrop();
}
const wrapClass = (name: string) => ({ ...grpClass(name), 'drop-into': !!srvTo.value && srvTo.value.group === name && !srvTo.value.mark });

/* The search placeholder disappears before it would be cut: a clipped word reads worse than none. */
const PH_SPARE = 4;
const phFits = ref(true);
let searchEl: HTMLInputElement | null = null;
const measure = document.createElement('canvas').getContext('2d');
function checkPh() {
  if (!searchEl || !measure) return;
  const cs = getComputedStyle(searchEl);
  measure.font = `${cs.fontWeight} ${cs.fontSize} ${cs.fontFamily}`;
  const room = searchEl.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight);
  phFits.value = measure.measureText(tr('Сервер')).width + PH_SPARE <= room;
}
const phRo = new ResizeObserver(checkPh);
function searchRef(el: unknown) {
  const e = el as HTMLInputElement | null;
  if (!e || e === searchEl) return;
  if (searchEl) phRo.unobserve(searchEl);
  searchEl = e;
  phRo.observe(e);
}
watch(lang, () => nextTick(checkPh));
document.fonts.ready.then(checkPh);
onBeforeUnmount(() => phRo.disconnect());

/* Collapsed: the add button docks into the bottom once the servers no longer fit.
   Any content change resizes the list until it overflows, so observing the list is enough. */
let listEl: HTMLElement | null = null;
const ro = new ResizeObserver(([en]) => {
  const el = en.target as HTMLElement;
  ui.sideDocked = el.scrollHeight > el.clientHeight;
  placeThumb();
  if (!ui.sideDocked) thumb.value?.classList.remove('on');
});
function listRef(el: unknown) {
  const e = el as HTMLElement | null;
  if (!e || e === listEl) return;
  if (listEl) ro.unobserve(listEl);
  listEl = e;
  ro.observe(e);
}
onBeforeUnmount(() => ro.disconnect());

/* Overlay scrollbar. Styled directly, so scrolling does not re-render anything. */
const THUMB_HIDE_MS = 2500;
const thumb = ref<HTMLElement | null>(null);
let thumbTimer = 0, thumbHeld = false;
function placeThumb() {
  const t = thumb.value;
  if (!t || !listEl) return;
  const { scrollTop, scrollHeight, clientHeight, offsetTop } = listEl;
  const h = Math.max(24, Math.round((clientHeight * clientHeight) / scrollHeight));
  const y = offsetTop + Math.round(((clientHeight - h) * scrollTop) / Math.max(1, scrollHeight - clientHeight));
  t.style.height = h + 'px';
  t.style.transform = `translateY(${y}px)`;
}
function hideThumb() {
  const t = thumb.value;
  if (!t) return;
  if (thumbHeld || t.matches(':hover')) thumbTimer = window.setTimeout(hideThumb, THUMB_HIDE_MS);
  else t.classList.remove('on');
}
function showThumb() {
  placeThumb();
  thumb.value?.classList.add('on');
  clearTimeout(thumbTimer);
  thumbTimer = window.setTimeout(hideThumb, THUMB_HIDE_MS);
}
function startThumbDrag(e: MouseEvent) {
  const t = thumb.value!, l = listEl!;
  const startY = e.clientY, startTop = l.scrollTop;
  const ratio = (l.scrollHeight - l.clientHeight) / Math.max(1, l.clientHeight - t.offsetHeight);
  const move = (ev: MouseEvent) => { l.scrollTop = startTop + (ev.clientY - startY) * ratio; };
  thumbHeld = true;
  t.classList.add('held');
  addEventListener('mousemove', move);
  addEventListener('mouseup', () => {
    removeEventListener('mousemove', move);
    thumbHeld = false;
    t.classList.remove('held');
    showThumb();
  }, { once: true });
}
</script>

<template>
  <aside class="side" :class="{ docked: ui.sideDocked }" :style="{ width: sideWidth + 'px' }">
    <template v-if="!ui.collapsed">
      <div class="side-top">
        <label class="search" :title="tr('Поиск серверов') + ' · ' + kbd('Ctrl P')"><Icon n="search" s="s" /><input :ref="searchRef" v-model="ui.search" :placeholder="phFits ? tr('Сервер') : ''" spellcheck="false" @keydown="sideKey"></label>
        <button class="ibtn" :title="tr('Добавить')" @click="openMenu('add', $event)"><Icon n="plus" /></button>
        <button class="ibtn" :title="tr('Сортировка и группы')" @click="openMenu('sort', $event, {}, 'right')"><Icon n="sort" /></button>
        <button class="ibtn" :title="tr('Скрыть серверы') + ' · ' + kbd('Ctrl B')" @click="toggleSide"><Icon n="panel" /></button>
      </div>
      <div v-if="!servers.length && !emptyGroups.size && !ui.search" class="side-empty">
        <Icon n="server" class="side-empty-ico" />
        <div class="side-empty-t">{{ tr('Серверов пока нет') }}</div>
        <div class="faint">{{ tr('Добавь первый, чтобы подключиться') }}</div>
        <button class="btn pri" @click="openServer(null)"><Icon n="plus" s="s" />{{ tr('Добавить сервер') }}</button>
        <button class="btn ghost" @click="openImport()"><Icon n="swap" s="s" />{{ tr('Импортировать') }}</button>
      </div>
      <div v-else :ref="listRef" class="side-list scroll" @scroll.passive="showThumb">
        <template v-for="g in sideGroups" :key="g.name">
          <div class="grp-wrap" :class="wrapClass(g.name)"
               @dragover="wrapOver(g, $event)" @dragleave="wrapLeave" @drop.prevent="wrapDrop">
            <div class="grp-head" @contextmenu.prevent="openMenu('grp', $event, { name: g.name })">
              <button class="grp" :class="{ closed: g.closed }" :title="tr(g.closed ? 'Развернуть группу' : 'Свернуть группу')" :draggable="!ui.search"
                      @click="toggleGroup(g.name)" @dragstart="grpDragStart(g.name, $event)" @dragend="grpDragEnd">
                <Icon n="chev" s="xs" class="chev" /><span class="grp-name">{{ g.name }}</span>
                <span v-if="g.total" class="grp-count"><span v-if="g.closed && g.live" class="live" :title="tr('Подключено: {n}', { n: g.live })"></span>{{ ui.search ? g.items.length : g.total }}</span>
              </button>
              <button class="ibtn grp-add" :title="tr('Добавить сервер в «{g}»', { g: g.name })" @click="openServer(null, false, g.name)"><Icon n="plus" s="s" /></button>
            </div>
            <div class="grp-body" :class="{ closed: g.closed }"><div>
              <div v-if="!g.total" class="grp-empty">{{ tr('Перетащите сюда серверы') }}</div>
              <div v-for="s in g.items" :key="s.id" class="srv-wrap" :class="srvClass(s.id)" :data-id="s.id">
                <button class="srv" :class="{ on: isOn(s.id), open: paneMarks(s.id).length }" :title="srvTitle(s) + '\n' + kbd(tr(ui.view === 'term' ? 'Ctrl+щелчок: в новой вкладке' : 'Ctrl+щелчок: в другой панели'))"
                        :tabindex="g.closed ? -1 : 0" :draggable="!ui.search" @click="pickServer(s.id, $event)" @contextmenu.prevent="openMenu('srv', $event, { id: s.id })"
                        @dragstart="srvDragStart(s.id, $event)" @dragend="srvDragEnd">
                  <span class="lead"><span class="dot" :class="srvState(s.id)"></span></span>
                  <span class="srv-name">{{ s.code }}</span>
                  <span class="srv-marks"><Icon v-for="k in paneMarks(s.id)" :key="k" :n="k === 0 ? 'pl' : 'pr'" s="s" :class="{ on: k === ui.focus }" /></span>
                </button>
                <button class="ibtn srv-term" :title="tr('Терминал') + ' ' + s.defaultUser + '@' + s.code" :tabindex="g.closed ? -1 : 0" @click="termOf(s.id)"><Icon n="term" s="s" /></button>
              </div>
            </div></div>
          </div>
        </template>
        <div v-if="!sideGroups.length" class="empty-note">{{ tr('Ничего не найдено') }}</div>
      </div>
    </template>
    <template v-else>
      <div class="side-top" style="justify-content:center">
        <button class="ibtn" :title="tr('Сортировка')" @click="openMenu('sort', $event)"><Icon n="sort" /></button>
        <button class="ibtn" :title="tr('Показать серверы') + ' · ' + kbd('Ctrl B')" @click="toggleSide"><Icon n="panel" /></button>
      </div>
      <div :ref="listRef" class="side-list scroll mini" @scroll.passive="showThumb">
        <template v-for="g in sideGroups" :key="g.name">
          <div class="grp-line" :title="g.name"></div>
          <button v-for="s in g.items" :key="s.id" class="srv mini" :class="{ on: isOn(s.id), open: paneMarks(s.id).length }" :title="srvTitle(s)"
                  @click="pickServer(s.id, $event)" @contextmenu.prevent="openMenu('srv', $event, { id: s.id })">
            <span class="lead"><span class="dot" :class="srvState(s.id)"></span></span><span class="srv-name">{{ s.code }}</span>
          </button>
        </template>
        <div class="grp-line"></div>
      </div>
      <div class="side-add"><button class="srv mini srv-add" :title="tr('Добавить')" @click="openMenu('add', $event)"><Icon n="plus" s="l" class="srv-ico" /></button></div>
    </template>
    <div ref="thumb" class="side-thumb" @mousedown.prevent="startThumbDrag"></div>
    <div class="handle-v" :title="tr('Изменить ширину · двойной щелчок: свернуть')" @mousedown.prevent="startSideDrag" @dblclick="toggleSide"></div>
  </aside>
</template>
