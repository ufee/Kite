<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue';
import type { Entry } from '../backend';
import { tr } from '../i18n';
import { copyText } from '../util/format';
import { isLocal } from '../util/paths';
import { HIDDEN_KEY, kbd } from '../util/kbd';
import { ui } from '../state/prefs';
import { act, menu, toast } from '../state/overlay';
import { collapseAllGroups, disconnect, emptyGroups, groupNames, moveServer, recent, srvBy, srvState, toggleGroup } from '../state/servers';
import {
  COLS, copyEntryPath, copyTo, inDrives, isText, newFolder, openChmod, openFile, openRow, panes, pickDest, refresh, removeSel, rowByName, setSource, startRename,
} from '../state/panes';
import { openTerm, termHere } from '../state/terms';
import { openPalette } from '../state/palette';
import { activeTunnels, openTunnels } from '../state/tunnels';
import { deleteGroup, deleteServer, moveToNewGroup, newGroup, openServer, renameGroupAsk } from '../state/serverCard';
import { clipJson, copyJson, openImport, pasteJson } from '../state/importExport';
import Icon from './Icon.vue';

/* A submenu flies out beside its item: on the right, or on the left when the screen ends. */
const sub = ref<{ top: number; side: 'left' | 'right' } | null>(null);
const subEl = ref<HTMLElement | null>(null);
/* "Paste from clipboard" is live only while the clipboard holds servers.json. */
const clip = ref(false);
// Keyed on open + id: reopening the same menu keeps its id, and the clipboard may have changed meanwhile.
const opened = () => (menu.key ? menu.id : '');
watch(opened, id => {
  sub.value = null;
  clip.value = false;
  if (menu.key === 'grp' || menu.key === 'sort' || menu.key === 'add') void clipJson().then(t => { if (opened() === id) clip.value = !!t; });
});
function openSub(ev: MouseEvent) {
  const item = ev.currentTarget as HTMLElement, box = item.closest('.menu')!.getBoundingClientRect();
  sub.value = { top: item.offsetTop - 6, side: box.right + 240 > innerWidth ? 'left' : 'right' };
  // A long list of groups would run off the bottom: lift it until it fits.
  nextTick(() => {
    const el = subEl.value, s = sub.value;
    if (!el || !s) return;
    const over = box.top + s.top + el.offsetHeight - (innerHeight - 8);
    if (over > 0) s.top = Math.max(-box.top + 8, s.top - over);
  });
}
/** Another item of the main menu closes the submenu; the padding on the way to it does not. */
function menuOver(ev: MouseEvent) {
  const mi = (ev.target as Element).closest('.mi');
  if (sub.value && mi && !mi.classList.contains('mi-sub') && !mi.closest('.menu.sub')) sub.value = null;
}

const d = computed(() => menu.data);
const pane = computed(() => (typeof d.value.i === 'number' ? panes[d.value.i] : null));
const srv = computed(() => srvBy(pane.value?.src));
const menuSrv = computed(() => srvBy(d.value.id));
const entry = (): Entry | undefined => rowByName(d.value.i, d.value.name);
function copyHost() {
  const s = menuSrv.value;
  if (!s) return;
  copyText(s.host);
  toast('Адрес скопирован', 'ok', null, 1800);
}
</script>

<template>
  <div v-if="menu.key" class="menu" :style="{ left: menu.x + 'px', top: menu.y + 'px', visibility: menu.ready ? 'visible' : 'hidden' }" @contextmenu.prevent @mouseover="menuOver">
    <template v-if="menu.key === 'src' && pane">
      <button class="mi" @click="act(() => setSource(d.i, 'local'))"><span class="mi-check"><Icon v-if="isLocal(pane.src)" n="check" s="s" /></span><Icon n="pc" s="s" class="faint" />{{ tr('Этот ПК') }}</button>
      <div class="sep"></div>
      <div class="mi-h">{{ tr('Недавние') }}</div>
      <button v-for="id in recent.filter(id => srvBy(id))" :key="id" class="mi" @click="act(() => setSource(d.i, id))">
        <span class="mi-check"><Icon v-if="pane.src === id" n="check" s="s" /></span><span class="lead"><span class="dot" :class="srvState(id)"></span></span>{{ srvBy(id)!.code }}<span class="mi-note">{{ srvBy(id)!.description }}</span>
      </button>
      <div class="sep"></div>
      <button class="mi" @click="act(() => openPalette(d.i))"><span class="mi-check"></span>{{ tr('Все серверы') }}<span class="mi-note">{{ kbd('Ctrl K') }}</span></button>
    </template>

    <template v-else-if="menu.key === 'user' && pane && srv">
      <div class="mi-h">{{ tr('Войти как') }}</div>
      <button v-for="u in srv.users" :key="u.name" class="mi" @click="act(() => setSource(d.i, pane!.src, u.name))">
        <span class="mi-check"><Icon v-if="pane.user === u.name" n="check" s="s" /></span>{{ u.name }}
        <span class="mi-note">{{ u.key === 'auto' ? tr('ключ: авто') : u.key }}{{ srv.defaultUser === u.name ? ' · ' + tr('по умолчанию') : '' }}</span>
      </button>
      <div class="sep"></div>
      <button class="mi" @click="act(() => openServer(srv!.id, true))"><span class="mi-check"><Icon n="plus" s="s" /></span>{{ tr('Добавить пользователя') }}</button>
      <button class="mi" @click="act(() => openServer(srv!.id))"><span class="mi-check"></span>{{ tr('Изменить сервер') }}</button>
    </template>

    <template v-else-if="menu.key === 'cols' && pane">
      <div class="mi-h">{{ tr('Колонки') }}</div>
      <button v-for="c in (isLocal(pane.src) ? COLS.slice(0, 2) : COLS)" :key="c.k" class="mi" @click="ui.cols[c.k] = !ui.cols[c.k]">
        <span class="mi-check"><Icon v-if="ui.cols[c.k]" n="check" s="s" /></span>{{ tr(c.t) }}
      </button>
      <div class="sep"></div>
      <button class="mi" @click="ui.hidden = !ui.hidden"><span class="mi-check"><Icon v-if="ui.hidden" n="check" s="s" /></span>{{ tr('Скрытые файлы') }}<span class="mi-note">{{ kbd(HIDDEN_KEY) }}</span></button>
    </template>

    <template v-else-if="menu.key === 'row' && pane">
      <template v-if="!d.drive">
        <button class="mi" :disabled="panes[1 - d.i].state !== 'ok'" @click="act(() => copyTo(d.i))"><span class="mi-check"></span>{{ tr('Передать') }}<span class="mi-note">F5</span></button>
        <div class="sep"></div>
      </template>
      <button v-if="d.dir" class="mi" @click="act(() => openRow(d.i, entry()))"><span class="mi-check"></span>{{ tr('Открыть') }}<span class="mi-note">Enter</span></button>
      <template v-else>
        <button class="mi" :disabled="!isText(d.name)" @click="act(() => openFile(d.i, entry(), 'view'))"><span class="mi-check"></span>{{ tr('Просмотр') }}<span class="mi-note">F3</span></button>
        <button class="mi" :disabled="!isText(d.name)" @click="act(() => openFile(d.i, entry(), 'edit'))"><span class="mi-check"></span>{{ tr('Редактировать') }}<span class="mi-note">F4</span></button>
      </template>
      <template v-if="!d.drive">
        <button class="mi" @click="act(() => pickDest(d.i))"><span class="mi-check"></span>{{ tr('Копировать в') }}</button>
        <button class="mi" @click="act(() => pickDest(d.i, true))"><span class="mi-check"></span>{{ tr('Переместить в') }}</button>
        <div class="sep"></div>
        <button class="mi" @click="act(() => startRename(d.i))"><span class="mi-check"></span>{{ tr('Переименовать') }}<span class="mi-note">F2</span></button>
      </template>
      <button v-if="!isLocal(pane.src)" class="mi" @click="act(() => openChmod(d.i))"><span class="mi-check"></span>{{ tr('Права и владелец') }}</button>
      <button class="mi" @click="act(() => copyEntryPath(d.i, d.name))"><span class="mi-check"></span>{{ tr('Копировать путь') }}</button>
      <button v-if="d.dir" class="mi" @click="act(() => termHere(d.i, d.name))"><span class="mi-check"></span>{{ tr('Терминал здесь') }}</button>
      <template v-if="!d.drive">
        <div class="sep"></div>
        <button class="mi danger" @click="act(() => removeSel(d.i))"><span class="mi-check"></span>{{ tr('Удалить') }}<span class="mi-note">Del</span></button>
      </template>
    </template>

    <template v-else-if="menu.key === 'blank'">
      <button v-if="!inDrives(d.i)" class="mi" @click="act(() => newFolder(d.i))"><span class="mi-check"></span>{{ tr('Новая папка') }}<span class="mi-note">F7</span></button>
      <button class="mi" @click="act(() => refresh(d.i))"><span class="mi-check"></span>{{ tr('Обновить') }}<span class="mi-note">{{ kbd('Ctrl R') }}</span></button>
      <template v-if="!inDrives(d.i)">
        <button class="mi" @click="act(() => termHere(d.i))"><span class="mi-check"></span>{{ tr('Терминал здесь') }}</button>
        <button class="mi" @click="act(() => copyEntryPath(d.i))"><span class="mi-check"></span>{{ tr('Копировать путь') }}</button>
      </template>
    </template>

    <template v-else-if="menu.key === 'srv' && menuSrv">
      <button class="mi" @click="act(() => { ui.focus = 0; setSource(0, menuSrv!.id); })"><span class="mi-check"><Icon n="pl" s="s" class="faint" /></span>{{ tr('Открыть слева') }}</button>
      <button class="mi" @click="act(() => { ui.focus = 1; setSource(1, menuSrv!.id); })"><span class="mi-check"><Icon n="pr" s="s" class="faint" /></span>{{ tr('Открыть справа') }}</button>
      <button class="mi" @click="act(() => openTerm(menuSrv!.id))"><span class="mi-check"><Icon n="term" s="s" class="faint" /></span>{{ tr('Терминал') }}</button>
      <button class="mi" @click="act(() => openTunnels(menuSrv!.id))"><span class="mi-check"><Icon n="link" s="s" class="faint" /></span>{{ tr('Туннели') }}</button>
      <div class="sep"></div>
      <button class="mi" @click="act(() => openServer(menuSrv!.id))"><span class="mi-check"></span>{{ tr('Изменить') }}</button>
      <button class="mi mi-sub" :class="{ hl: sub }" @mouseenter="openSub" @click="openSub"><span class="mi-check"></span>{{ tr('Переместить в группу') }}<Icon n="chev" s="s" class="mi-more" /></button>
      <div v-if="sub" ref="subEl" class="menu sub" :class="sub.side" :style="{ top: sub.top + 'px' }">
        <button v-for="g in groupNames()" :key="g" class="mi" :disabled="g === menuSrv.group" @click="act(() => moveServer(menuSrv!.id, g))">
          <span class="mi-check"><Icon v-if="g === menuSrv.group" n="check" s="s" /></span><span class="ell">{{ g }}</span>
        </button>
        <div class="sep"></div>
        <button class="mi" @click="act(() => moveToNewGroup(menuSrv!.id))"><span class="mi-check"><Icon n="plus" s="s" class="faint" /></span>{{ tr('Новая группа') }}</button>
      </div>
      <button class="mi" @click="act(copyHost)"><span class="mi-check"></span>{{ tr('Копировать адрес') }}<span class="mi-note">{{ menuSrv.host }}</span></button>
      <button class="mi" :title="tr('Без паролей')" @click="act(() => copyJson({ id: menuSrv!.id }))"><span class="mi-check"></span>{{ tr('Копировать JSON') }}</button>
      <button v-if="srvState(menuSrv.id) === 'live' || activeTunnels.some(r => r.serverId === menuSrv!.id)" class="mi" @click="act(() => disconnect(menuSrv!.id))"><span class="mi-check"></span>{{ tr('Отключиться') }}</button>
      <div class="sep"></div>
      <button class="mi danger" @click="act(() => deleteServer(menuSrv!.id))"><span class="mi-check"></span>{{ tr('Удалить из списка') }}</button>
    </template>

    <template v-else-if="menu.key === 'grp'">
      <button class="mi" @click="act(() => openServer(null, false, d.name))"><span class="mi-check"><Icon n="plus" s="s" class="faint" /></span>{{ tr('Добавить сервер') }}</button>
      <!-- A search shows every group open: the collapse would look like nothing happened. -->
      <template v-if="!ui.search">
        <button class="mi" @click="act(() => toggleGroup(d.name))"><span class="mi-check"><Icon :n="ui.closed[d.name] ? 'chev' : 'chevUp'" s="s" class="faint" /></span>{{ tr(ui.closed[d.name] ? 'Развернуть группу' : 'Свернуть группу') }}</button>
      </template>
      <button class="mi" @click="act(() => renameGroupAsk(d.name))"><span class="mi-check"></span>{{ tr('Переименовать') }}</button>
      <div class="sep"></div>
      <button class="mi" :disabled="emptyGroups.has(d.name)" @click="act(() => openImport('export', d.name))"><span class="mi-check"></span>{{ tr('Экспорт группы') }}</button>
      <button class="mi" @click="act(() => openImport('import', d.name))"><span class="mi-check"></span>{{ tr('Импорт в группу') }}</button>
      <button class="mi" :disabled="emptyGroups.has(d.name)" :title="tr('Без паролей')" @click="act(() => copyJson({ group: d.name }))"><span class="mi-check"></span>{{ tr('Копировать JSON') }}</button>
      <button class="mi" :disabled="!clip" :title="clip ? '' : tr('В буфере нет JSON серверов')" @click="act(() => pasteJson(d.name))"><span class="mi-check"></span>{{ tr('Вставить из буфера') }}</button>
      <div class="sep"></div>
      <button class="mi danger" @click="act(() => deleteGroup(d.name))"><span class="mi-check"></span>{{ tr('Удалить группу') }}</button>
    </template>

    <template v-else-if="menu.key === 'add'">
      <button class="mi" @click="act(() => openServer(null))"><span class="mi-check"><Icon n="server" s="s" class="faint" /></span>{{ tr('Новый сервер') }}</button>
      <button class="mi" @click="act(newGroup)"><span class="mi-check"><Icon n="folder" s="s" class="faint" /></span>{{ tr('Новая группа') }}</button>
      <div class="sep"></div>
      <button class="mi" :disabled="!clip" :title="clip ? '' : tr('В буфере нет JSON серверов')" @click="act(() => pasteJson())"><span class="mi-check"><Icon n="json" s="s" class="faint" /></span>{{ tr('Вставить из буфера') }}</button>
      <button class="mi" @click="act(() => openImport())"><span class="mi-check"><Icon n="swap" s="s" class="faint" /></span>{{ tr('Импорт из файла') }}</button>
    </template>

    <template v-else-if="menu.key === 'sort'">
      <div class="mi-h">{{ tr('Сортировка') }}</div>
      <button class="mi" @click="act(() => { ui.sideSort = 'name'; })"><span class="mi-check"><Icon v-if="ui.sideSort === 'name'" n="check" s="s" /></span>{{ tr('По имени') }}</button>
      <button class="mi" @click="act(() => { ui.sideSort = 'recent'; })"><span class="mi-check"><Icon v-if="ui.sideSort === 'recent'" n="check" s="s" /></span>{{ tr('Недавние сверху') }}</button>
      <button class="mi" :title="tr('Порядок задаётся перетаскиванием')" @click="act(() => { ui.sideSort = 'manual'; })"><span class="mi-check"><Icon v-if="ui.sideSort === 'manual'" n="check" s="s" /></span>{{ tr('Вручную') }}<span class="mi-note">{{ tr('перетаскиванием') }}</span></button>
      <template v-if="!ui.collapsed">
        <div class="sep"></div>
        <button class="mi" @click="act(() => collapseAllGroups(true))"><span class="mi-check"></span>{{ tr('Свернуть группы') }}</button>
        <button class="mi" @click="act(() => collapseAllGroups(false))"><span class="mi-check"></span>{{ tr('Развернуть группы') }}</button>
      </template>
      <div class="sep"></div>
      <button class="mi" :title="tr('Все серверы, без паролей')" @click="act(() => copyJson(null))"><span class="mi-check"></span>{{ tr('Копировать JSON') }}</button>
      <button class="mi" :disabled="!clip" :title="clip ? '' : tr('В буфере нет JSON серверов')" @click="act(() => pasteJson())"><span class="mi-check"></span>{{ tr('Вставить из буфера') }}</button>
    </template>
  </div>
</template>
