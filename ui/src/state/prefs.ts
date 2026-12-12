/* Interface preferences and settings. They are read from settings.json before the first paint (see persist.ts). */
import { computed, reactive, ref, watch } from 'vue';
import { lang, systemLang, type Lang } from '../i18n';

export type View = 'files' | 'both' | 'term';
export type ColKey = 'size' | 'date' | 'perm' | 'owner' | 'group';

export const ui = reactive({
  theme: 'dark' as 'dark' | 'light' | 'system',
  view: 'both' as View,
  sideW: 232,
  split: 0.5,
  collapsed: false,
  termH: 244,
  closed: {} as Record<string, boolean>,
  sideSort: 'name' as 'name' | 'recent' | 'manual',
  search: '',
  cols: { size: true, date: true, perm: true, owner: true, group: true } as Record<ColKey, boolean>,
  hidden: true,
  /** Long lines wrap in the viewer. */
  wrap: false,
  focus: 0,
  drag: null as null | 'side' | 'split' | 'term',
  dnd: null as null | { from: number; names: string[] },
  stackH: 600,
  noanim: false,
  queueOpen: false,
  logOpen: false,
  logErr: false,
  logOnlyErr: false,
  vw: innerWidth,
  vh: innerHeight,
  copied: null as null | number,
  term: null as null | number,
  sideDocked: false,
});

/** The part of `ui` that settings.json keeps: look and layout, not what is open right now. */
export const UI_KEPT = ['theme', 'view', 'sideW', 'split', 'collapsed', 'termH', 'closed', 'sideSort', 'cols', 'hidden', 'wrap'] as const;

export interface Settings {
  parallel: number;
  conflict: 'ask' | 'replace' | 'both' | 'skip';
  keepTime: boolean;
  keyMode: 'auto' | 'file';
  keyFile: string;
  agentFwd: boolean;
  strictHost: boolean;
  termFont: number;
  /** Windows: pwsh, powershell or cmd. Linux: a path starting with `/`; anything else is `$SHELL`. */
  shell: string;
  copyOnSelect: boolean;
  saveTermHistory: boolean;
  autosave: boolean;
  editor: 'system' | 'npp' | 'code';
  /** F3: Kite's own viewer or an external program (a server file goes there as a read-only copy). */
  viewer: 'builtin' | 'system' | 'npp' | 'code';
  lang: Lang;
  /** Windows: closing the window hides Kite in the tray; quit from the tray icon menu. */
  tray: boolean;
  /** On start Kite asks GitHub Releases whether there is a newer version. */
  updates: boolean;
}

export const settings = reactive<Settings>({
  parallel: 3, conflict: 'ask', keepTime: true, keyMode: 'auto', keyFile: '', agentFwd: false,
  strictHost: true, termFont: 13, shell: 'pwsh', copyOnSelect: true, saveTermHistory: false, autosave: true, editor: 'system', viewer: 'builtin',
  lang: systemLang(), tray: true, updates: true,
});

const sysDark = ref(matchMedia('(prefers-color-scheme: dark)').matches);
matchMedia('(prefers-color-scheme: dark)').addEventListener('change', e => { sysDark.value = e.matches; });
export const theme = computed(() => (ui.theme === 'system' ? (sysDark.value ? 'dark' : 'light') : ui.theme));
export function toggleTheme() { ui.theme = theme.value === 'dark' ? 'light' : 'dark'; }

watch(() => settings.lang, l => { lang.value = l; document.documentElement.lang = l; }, { immediate: true });
watch(theme, t => { document.documentElement.dataset.theme = t; }, { immediate: true });
