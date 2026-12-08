/* The shortcut key: Ctrl on Windows and Linux, ⌘ on macOS, where Ctrl keeps its terminal and text-field meanings (Ctrl C, Ctrl K, Ctrl A…). */
import { LOCAL_MAC } from './paths';

/** The app's shortcut modifier is down. Windows and Linux also take ⌘ (the Super key is rarely seen there). */
export const modKey = (e: KeyboardEvent) => (LOCAL_MAC ? e.metaKey : e.ctrlKey || e.metaKey);

/** Hidden files: Ctrl H; on macOS ⌘⇧. as in the Finder, since ⌘H hides the app there. */
export const HIDDEN_KEY = LOCAL_MAC ? 'Ctrl Shift .' : 'Ctrl H';

/** A shortcut label as this platform writes it: `Ctrl K` → `⌘K`, `Alt ←` → `⌥←` on macOS; unchanged elsewhere. */
export function kbd(label: string): string {
  if (!LOCAL_MAC) return label;
  // The space after a modifier goes ("⌘K"), except before a "+" ("⌘ + click").
  return label.replace(/\bCtrl\b(?: (?!\+))?/g, '⌘').replace(/\bAlt\b(?: (?!\+))?/g, '⌥').replace(/\bShift\b(?: (?!\+))?/g, '⇧');
}
