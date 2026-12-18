export function formatWordCount(value: string | null | undefined): string {
  if (!value || !/^\d+$/.test(value)) return "字数暂无";
  const count = Number(value);
  if (!Number.isSafeInteger(count)) return "字数暂无";
  return count < 10_000 ? `${count} 字` : `${Number((count / 10_000).toFixed(2))} 万字`;
}
