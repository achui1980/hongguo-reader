import type { ChapterPacing } from "./local-library";

export function pacingMeta(pacing: ChapterPacing): { label: string; className: string } {
  switch (pacing) {
    case "climax":
      return { label: "高潮冲突", className: "heatmap-score-5" };
    case "plot":
      return { label: "主线推进", className: "heatmap-score-4" };
    case "setup":
      return { label: "伏笔铺垫", className: "heatmap-score-3" };
    case "filler":
      return { label: "日常水章", className: "heatmap-score-2" };
  }
}
