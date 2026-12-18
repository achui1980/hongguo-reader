import { BookCover } from "./BookCover";
import { Button } from "./components/ui/button";
import type { OnlineCard } from "./online-library";
import { formatWordCount } from "./word-count";

type Props = {
  book: OnlineCard;
  sourceName: string;
  onDetail: () => void;
  rank?: number;
};

export function DiscoverBookCard({ book, sourceName, onDetail, rank }: Props) {
  return (
    <li className="discover-book-card">
      <div className="discover-book-cover"><BookCover bookId={book.id} title={book.title} coverUrl={book.cover_url} /></div>
      <div className="discover-book-info">
        {rank !== undefined && <span className="trend-rank" aria-label={`小说顺序 ${rank}`}>{rank}</span>}
        {rank === undefined ? <h2>{book.title}</h2> : <h3>{book.title}</h3>}
        <p className="discover-book-author">{book.author || "作者未知"}</p>
        <p className="discover-book-facts">
          <strong>{book.rating || "暂无评分"}</strong>
          <span>{book.category || "分类暂无"} · {book.status || "状态未知"}</span>
        </p>
        <p className="discover-meta">{formatWordCount(book.words)}</p>
        <p className="discover-book-readers">近14天阅读人数：{book.reads || "暂无数据"}</p>
        <p className="discover-abstract">{book.description?.trim() || "暂无简介"}</p>
      </div>
      <div className="discover-book-actions">
        <span>{sourceName}</span>
        <Button aria-label={`查看《${book.title}》详情`} onClick={onDetail}>详情</Button>
      </div>
    </li>
  );
}
