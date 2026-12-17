import type { Server, ServerId } from '../backend/types';

export type JumpProblem = 'cycle' | 'missing' | 'invalid';
interface Route {
  /** Jump servers in connection order, excluding the destination. */
  hops: Server[];
  error?: { problem: JumpProblem; server: string };
}

/** Resolve from the current card (possibly unsaved), not from its previous saved route. */
export function jumpRoute(byId: ReadonlyMap<ServerId, Server>, target: { id: ServerId | null; code: string; jumpServerId?: ServerId | null }): Route {
  const seen = new Set(target.id == null ? [] : [target.id]);
  const hops: Server[] = [];
  let id = target.jumpServerId, owner = target.code;
  while (id != null) {
    const s = byId.get(id);
    if (!id || !s) return { hops: [], error: { problem: 'missing', server: owner } };
    if (seen.has(id)) return { hops: [], error: { problem: 'cycle', server: s.code } };
    if (!s.host.trim() || !(s.port > 0 && s.port <= 65535) || !s.defaultUser.trim() || !s.users.some(u => u.name === s.defaultUser)) {
      return { hops: [], error: { problem: 'invalid', server: s.code } };
    }
    seen.add(id);
    hops.push(s);
    owner = s.code;
    id = s.jumpServerId;
  }
  return { hops: hops.reverse() };
}

/** Follow references backwards, even across a broken or cyclic route. A whole batch may be removed together. */
export function jumpDependents(servers: Server[], roots: ServerId[]): Server[] {
  const children = new Map<ServerId, Server[]>();
  for (const s of servers) {
    if (s.jumpServerId == null) continue;
    const list = children.get(s.jumpServerId) ?? [];
    list.push(s);
    children.set(s.jumpServerId, list);
  }
  const seen = new Set(roots), result: Server[] = [];
  for (const id of seen) {
    for (const child of children.get(id) ?? []) {
      if (seen.has(child.id)) continue;
      seen.add(child.id);
      result.push(child);
    }
  }
  return result;
}
