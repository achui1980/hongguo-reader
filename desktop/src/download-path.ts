export function suggestedChapterMp3Path(baseDir: string, chapterTitle: string): string {
  const raw = chapterTitle.trim() || "章节";
  const clean = Array.from(raw)
    .slice(0, 60)
    .map((ch) => (ch.charCodeAt(0) < 32 || ch.charCodeAt(0) === 127 || '<>:"/\\|?*'.includes(ch) ? "_" : ch))
    .join("")
    .trim();
  const name = `栖读 - ${clean || "章节"}.mp3`;
  if (!baseDir.trim()) return name;
  const sep = baseDir.includes("\\") && !baseDir.includes("/") ? "\\" : "/";
  const prefix = baseDir.replace(/[\\/]+$/, "");
  return `${prefix}${sep}${name}`;
}

export function suggestedTxtPath(baseDir: string, title: string): string {
  const clean = Array.from(title.trim() || "正文")
    .slice(0, 60)
    .map((ch) => (ch.charCodeAt(0) < 32 || ch.charCodeAt(0) === 127 || '<>:"/\\|?*'.includes(ch) ? "_" : ch))
    .join("")
    .trim();
  const name = `栖读 - ${clean || "正文"}.txt`;
  if (!baseDir.trim()) return name;
  const sep = baseDir.includes("\\") && !baseDir.includes("/") ? "\\" : "/";
  return `${baseDir.replace(/[\\/]+$/, "")}${sep}${name}`;
}
