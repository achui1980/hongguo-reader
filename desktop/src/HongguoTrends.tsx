import { useEffect, useRef, useState } from "react";
import { Button } from "./components/ui/button";
import { readOnlineTrends, type TrendGroup } from "./online-library";

export function HongguoTrends({ active, writable, onSearch }: { active: boolean; writable: boolean; onSearch: (keyword: string) => void }) {
  const [groups, setGroups] = useState<TrendGroup[]>([]);
  const [state, setState] = useState<{ busy?: boolean; error?: string }>({});
  const initialized = useRef(false);
  const generation = useRef(0);
  useEffect(() => () => { generation.current += 1; }, []);
  useEffect(() => {
    if (active && writable && !initialized.current) { initialized.current = true; void load(); }
  }, [active, writable]);

  async function load() {
    if (!writable) return;
    const version = ++generation.current;
    setState({ busy: true });
    try {
      const loaded = await readOnlineTrends();
      if (version !== generation.current) return;
      setGroups(loaded);
      setState({});
    } catch (error) { if (version === generation.current) setState({ error: String(error) }); }
  }

  if (!active) return null;
  return <section aria-label="红果热搜">
    <div className="discovery-heading"><p className="discover-meta">按红果返回顺序展示，点击热词搜索小说。</p><Button variant="ghost" disabled={Boolean(state.busy)} onClick={() => void load()}>刷新热搜</Button></div>
    {state.busy && <p role="status">正在加载热搜…</p>}
    {state.error && <div><p role="alert" className="save-error">{state.error}</p><Button onClick={() => void load()}>重试热搜</Button></div>}
    {!state.busy && !state.error && !groups.some((group) => group.entries.length) && <p role="status">暂无热搜词。</p>}
    {groups.map((group, i) => <section key={i} className="trend-group">
      <h2>{group.title}</h2>
      <ol>{group.entries.map((entry, index) => <li key={index}><Button variant="ghost" disabled={!entry.keyword.trim()} aria-label={`搜索热词：${entry.keyword}`} onClick={() => onSearch(entry.keyword)}><span className="trend-rank">{index + 1}</span><span>{entry.keyword}</span><small>{entry.heat}</small></Button></li>)}</ol>
    </section>)}
  </section>;
}
