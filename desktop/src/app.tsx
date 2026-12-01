import { useLayoutEffect, useState } from "react";
import { BookOpen, Moon, Sun } from "lucide-react";
import { Button } from "./components/ui/button";

const scenes = [
  ["discover", "发现"],
  ["collection", "收藏"],
  ["reader", "沉浸阅读"],
] as const;
type Scene = (typeof scenes)[number][0];

export function App() {
  const [scene, setScene] = useState<Scene>("reader");
  const [night, setNight] = useState(false);

  useLayoutEffect(() => {
    document.documentElement.dataset.theme = night ? "night" : "paper";
  }, [night]);

  return (
    <div className="desktop">
      <header className="toolbar">
        <div className="brand"><BookOpen aria-hidden="true" />栖读</div>
        <nav className="scene-navigation" aria-label="主导航">
          {scenes.map(([id, label]) => (
            <Button key={id} variant="ghost" aria-pressed={scene === id} onClick={() => setScene(id)}>
              {label}
            </Button>
          ))}
        </nav>
        <div className="actions">
          <Button aria-label="夜间模式" aria-pressed={night} size="icon" variant="ghost" onClick={() => setNight(!night)}>
            {night ? <Sun aria-hidden="true" /> : <Moon aria-hidden="true" />}
          </Button>
        </div>
      </header>

      <main className="workspace">
        {scene === "reader" ? (
          <article className="chapter">
            <header className="chapter-heading">
              <p className="eyebrow">雾渡手记 / 第 01 章</p>
              <h1>江南来的雨</h1>
              <p className="chapter-meta">卷一 · 南岸</p>
            </header>
            <div className="chapter-text">
              <p>入夜以后，江面上的雨细得像雾。渡口已经收了最后一班船，唯独靠岸的木桩上，还挂着一盏颜色很旧的灯。</p>
              <p>沈砚提着一只空书箱走下石阶。雨水沿着箱角滴进江里，他停了一会儿，听对岸有人敲了三下梆子。</p>
              <p>「要过江吗？」身后有人问。那人撑着一把青竹伞，伞面被水汽润得极深，像从山里裁下来的一小片夜色。</p>
              <p>他回身看去，渡口的灯在水里轻轻摇晃。那人什么也没再说，只把伞往他这边偏了一点。</p>
            </div>
          </article>
        ) : (
          <section className="empty-scene">
            <p className="eyebrow">桌面开发预览</p>
            <h1>{scene === "collection" ? "我的收藏" : "发现书城"}</h1>
            <p>{scene === "collection" ? "当前预览没有连接书库。" : "当前预览尚未连接在线书城。"}</p>
            <Button onClick={() => setScene("reader")}><BookOpen aria-hidden="true" />阅读示例章节</Button>
          </section>
        )}
      </main>
      <footer className="status"><span>栖读 · 桌面开发预览</span><span>{scene === "reader" ? "示例章节" : "独立预览"}</span></footer>
    </div>
  );
}
