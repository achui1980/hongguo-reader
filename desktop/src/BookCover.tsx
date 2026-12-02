import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";

type CoverReply = { state: "ready"; data_url: string } | { state: "pending" | "missing" };
export function BookCover({ bookId, title, coverUrl }: { bookId: string; title: string; coverUrl?: string }) {
  const element = useRef<HTMLSpanElement>(null);
  const [image, setImage] = useState<string>();
  useEffect(() => {
    let active = true, visible = false, inFlight = false, resolved = false;
    let timer: number | undefined;
    setImage(undefined);
    if (!coverUrl?.startsWith("https://")) return;
    let deadline = 0;
    async function load() {
      if (!active || !visible || resolved || inFlight || !element.current?.getClientRects().length) return;
      inFlight = true;
      try {
        const reply = await invoke<CoverReply>("cover_image", { bookId });
        if (!active || !visible || !element.current?.getClientRects().length) return;
        if (reply.state === "ready" && reply.data_url.startsWith("data:image/png;base64,")) { resolved = true; setImage(reply.data_url); }
        else if (reply.state === "pending" && performance.now() < deadline) timer = window.setTimeout(() => void load(), 500);
        else if (reply.state === "missing") resolved = true;
      } catch { if (visible) resolved = true; /* Keep the legacy failure placeholder. */ }
      finally { inFlight = false; }
    }
    const observer = new IntersectionObserver((entries) => {
      visible = entries.some((entry) => entry.isIntersecting);
      window.clearTimeout(timer);
      if (visible && !resolved) { deadline = performance.now() + 60000; void load(); }
    }, { root: document.querySelector(".workspace"), rootMargin: "200px" });
    if (element.current) observer.observe(element.current);
    return () => { active = false; observer.disconnect(); window.clearTimeout(timer); };
  }, [bookId, coverUrl]);
  return <span ref={element} className="book-cover">{image
    ? <img src={image} alt={`《${title}》封面`} onError={() => setImage(undefined)} />
    : <span aria-label={`《${title}》暂无封面`} className="cover-placeholder" role="img">{title.slice(0, 1) || "书"}</span>}
  </span>;
}
