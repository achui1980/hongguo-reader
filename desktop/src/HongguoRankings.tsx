import { useEffect, useRef, useState } from "react";
import { Button } from "./components/ui/button";
import { DiscoverBookCard } from "./DiscoverBookCard";
import { discoveryOptions, RANKING_OPTIONS, readOnlineRankings, type DiscoveryCategory, type RankingQuery, type RankingView } from "./online-library";

export function HongguoRankings({ active, writable, sourceName, onDetail }: { active: boolean; writable: boolean; sourceName: string; onDetail: (id: string) => void }) {
  const [categories, setCategories] = useState<DiscoveryCategory[]>([]);
  const [query, setQuery] = useState<RankingQuery>({ category_id: 1, kind: "high_score" });
  const [view, setView] = useState<RankingView>();
  const [state, setState] = useState<{ busy?: boolean; error?: string }>({});
  const initialized = useRef(false);
  const generation = useRef(0);
  useEffect(() => () => { generation.current += 1; }, []);
  useEffect(() => {
    if (active && writable && !initialized.current) { initialized.current = true; void load(query); }
  }, [active, writable]);

  async function load(request: RankingQuery) {
    if (!writable) return;
    const version = ++generation.current;
    setQuery(request);
    setView(undefined);
    setState({ busy: true });
    try {
      if (!categories.length) {
        const options = (await discoveryOptions()).filter((category) => category.id !== 0);
        if (version !== generation.current) return;
        if (!options.some((category) => category.id === request.category_id)) throw new Error("无效的排行榜分类");
        setCategories(options);
      }
      const loaded = await readOnlineRankings(request);
      if (version !== generation.current) return;
      if (loaded.query.category_id !== request.category_id || loaded.query.kind !== request.kind) throw new Error("排行榜响应与所选分类不符");
      setView(loaded);
      setState({});
    } catch (error) { if (version === generation.current) setState({ error: String(error) }); }
  }

  if (!active) return null;
  return <section aria-label="红果排行榜">
    <div className="discovery-filters">
      <label>小说分类<select aria-label="榜单分类" value={query.category_id} onChange={(event) => void load({ ...query, category_id: Number(event.target.value) })}>{categories.map((category) => <option key={category.id} value={category.id}>{category.label}</option>)}</select></label>
      <label>榜单类型<select aria-label="榜单类型" value={query.kind} onChange={(event) => void load({ ...query, kind: event.target.value as RankingQuery["kind"] })}>{RANKING_OPTIONS.map((option) => <option key={option.kind} value={option.kind}>{option.label}</option>)}</select></label>
      <Button variant="ghost" disabled={Boolean(state.busy)} onClick={() => void load(query)}>刷新排行榜</Button>
    </div>
    <p className="discover-meta">按红果返回的分类小说顺序展示，不是全站排行榜；当前接口不提供翻页。</p>
    {state.busy && <p role="status">正在加载排行榜…</p>}
    {state.error && <div><p role="alert" className="save-error">{state.error}</p><Button onClick={() => void load(query)}>重试排行榜</Button></div>}
    {view && <>
      <h2>{view.title}</h2><p className="discover-meta">{view.description}</p>
      <p className="discover-meta">榜单标称 {view.total} 项，本次展示 {view.books.length} 本小说。</p>
      {!view.books.length && <p role="status">该分类暂无可展示的榜单小说。</p>}
      <ol className="shelf-books discover-books">{view.books.map((book, index) => <DiscoverBookCard key={book.id} book={book} sourceName={sourceName} rank={index + 1} onDetail={() => onDetail(book.id)} />)}</ol>
    </>}
  </section>;
}
