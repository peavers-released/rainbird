/**
 * How the command palette ranks pages and actions against what was typed:
 * every word must start a word of the label, its keywords or its context,
 * and a label that starts with the query ranks first. Instant and the same
 * every time.
 */
export type Candidate = { id: string; label: string; context?: string; keywords?: string };

const words = (text: string) => text.toLowerCase().split(/[^a-z0-9]+/).filter(Boolean);

export function score(query: string, c: Candidate): number {
  const q = words(query);
  if (q.length === 0) return 0;
  const label = words(c.label);
  const all = [...label, ...words(c.keywords ?? ""), ...words(c.context ?? "")];
  if (!q.every((w) => all.some((x) => x.startsWith(w)))) return -1;
  const joined = c.label.toLowerCase();
  if (joined.startsWith(query.trim().toLowerCase())) return 3;
  return q.every((w) => label.some((x) => x.startsWith(w))) ? 2 : 1;
}

export function rank<T extends Candidate>(query: string, items: T[], limit: number): T[] {
  return items
    .map((item, i) => ({ item, i, s: score(query, item) }))
    .filter((r) => r.s > 0)
    .sort((a, b) => b.s - a.s || a.i - b.i)
    .slice(0, limit)
    .map((r) => r.item);
}
