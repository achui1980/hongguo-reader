export type TextMatch = { start: number; end: number };
export function matchStillValid(text: string, match: TextMatch, query: string): boolean {
  const bytes = new TextEncoder().encode(text);
  if (!Number.isInteger(match.start) || !Number.isInteger(match.end) || match.start < 0 || match.end > bytes.length || match.end <= match.start) return false;
  try { return new TextDecoder("utf-8", { fatal: true }).decode(bytes.subarray(match.start, match.end)) === query; }
  catch { return false; }
}
export function findMatches(text: string, query: string): TextMatch[] {
  query = query.trim();
  if (!query) return [];
  const encoder = new TextEncoder(), size = encoder.encode(query).length;
  const matches: TextMatch[] = [];
  let cursor = 0, bytes = 0;
  for (;;) {
    const start = text.indexOf(query, cursor);
    if (start < 0) break;
    bytes += encoder.encode(text.slice(cursor, start)).length;
    matches.push({ start: bytes, end: bytes + size });
    bytes += size;
    cursor = start + query.length;
  }
  return matches;
}
export function stepMatch(index: number, count: number, direction: 1 | -1): number {
  if (!count) return -1;
  if (index < 0) return direction === 1 ? 0 : count - 1;
  return (index + direction + count) % count;
}
