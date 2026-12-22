import { before, after, test } from "node:test";
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";
import { chromium } from "playwright";

let server, browser, url;
test("aggregate books render before completion, partial failure retries and final pages replace provisional ordering", async()=>{
  const {page,context,errors}=await fixture();
  try {
    await page.goto(url);
    await page.evaluate(()=>{window.pauseBrowse=true;});
    await page.getByRole("navigation",{name:"主导航"}).getByRole("button",{name:"发现",exact:true}).click();
    await page.getByRole("button",{name:"书城",exact:true}).click();
    await page.waitForFunction(()=>window.browseJobs.length===1);
    await page.evaluate(()=>window.browseJobs[0].progress({books:[{id:"300",title:"首批已可见",author:"作者"}],completed:1,total:11}));
    await page.waitForTimeout(80);
    assert.equal(await page.getByRole("heading",{name:"首批已可见",exact:true}).count(),1,"first books must appear while aggregate IPC is still pending");
    await page.getByText("正在汇总分类 1/11…",{exact:true}).waitFor();
    assert.equal(await page.getByRole("button",{name:"加载更多书籍",exact:true}).count(),0);
    await page.evaluate(()=>window.browseJobs[0].fail());
    await page.getByText("汇总未完成，当前书籍仅为部分结果。",{exact:true}).waitFor();
    await page.getByRole("button",{name:"重试书城",exact:true}).click();
    await page.waitForFunction(()=>window.browseJobs.length===2);
    await page.evaluate(()=>{window.browseJobs[0].progress({books:[{id:"999",title:"旧请求迟到",author:"作者"}],completed:2,total:11});window.browseJobs[1].progress({books:[{id:"300",title:"重新汇总",author:"作者"}],completed:1,total:11});});
    await page.getByRole("heading",{name:"重新汇总",exact:true}).waitFor();
    assert.equal(await page.getByRole("heading",{name:"旧请求迟到",exact:true}).count(),0);
    await page.evaluate(()=>window.browseJobs[1]());
    await page.getByRole("heading",{name:"书城首卷",exact:true}).waitFor();
    assert.equal(await page.getByRole("heading",{name:"重新汇总",exact:true}).count(),0);
    await page.getByRole("button",{name:"加载更多书籍",exact:true}).click();
    await page.waitForFunction(()=>window.browseJobs.length===3);
    await page.evaluate(()=>window.browseJobs[2].progress({books:[{id:"100",title:"重复首卷",author:"作者"},{id:"300",title:"续页暂存",author:"作者"}],completed:1,total:11}));
    await page.getByRole("heading",{name:"续页暂存",exact:true}).waitFor();
    assert.equal(await page.getByRole("heading",{name:"书城首卷",exact:true}).count(),1);
    await page.evaluate(()=>window.browseJobs[2].fail());
    await page.getByText("汇总未完成，当前书籍仅为部分结果。",{exact:true}).waitFor();
    await page.evaluate(()=>{window.failBrowse=true;});
    await page.getByRole("button",{name:"重试书城",exact:true}).click();
    await page.getByText("Error: fixture browse failed",{exact:true}).waitFor();
    assert.equal(await page.getByRole("heading",{name:"续页暂存",exact:true}).count(),0,"retry must restore committed books if it fails before another partial");
    await page.evaluate(()=>{window.failBrowse=false;});
    await page.getByRole("button",{name:"重试书城",exact:true}).click();
    await page.waitForFunction(()=>window.browseJobs.length===4);
    await page.evaluate(()=>{window.browseJobs[3].progress({books:[{id:"300",title:"续页重新暂存",author:"作者"}],completed:1,total:11});window.browseJobs[3]();});
    await page.getByRole("heading",{name:"书城次卷",exact:true}).waitFor();
    assert.equal(await page.getByRole("heading",{name:"续页暂存",exact:true}).count(),0);
    await page.setViewportSize({width:520,height:720});
    assert.ok(await page.locator(".workspace").evaluate(el=>el.scrollWidth<=el.clientWidth));
    assert.deepEqual(errors,[]);
  } finally {await context.close();}
});

test("search results automatically load the next page when the discovery scroller reaches the bottom", async () => {
  const { context, page, errors } = await fixture();
  try {
    await page.getByRole("button", { name: "发现", exact: true }).click();
    await page.evaluate(() => { window.longSearch = true; });
    await page.getByLabel("搜索红果小说").fill("长搜索");
    await page.getByRole("button", { name: "搜索", exact: true }).click();
    await page.getByRole("heading", { name: "长搜索第30本", exact: true }).waitFor();
    const workspace = page.locator(".workspace");
    await workspace.evaluate((element) => { element.scrollTop = element.scrollHeight; });
    await page.getByRole("heading", { name: "长搜索续页", exact: true }).waitFor();
    assert.equal(await page.evaluate(() => window.calls.filter((call) => call.command === "online_search" && call.args.offset === 3).length), 1);
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("bookstore automatically loads the next page when the discovery scroller reaches the bottom", async () => {
  const { context, page, errors } = await fixture();
  try {
    await page.getByRole("button", { name: "发现", exact: true }).click();
    await page.evaluate(() => { window.longBrowse = true; });
    await page.getByRole("navigation", { name: "红果发现入口" }).getByRole("button", { name: "书城", exact: true }).click();
    await page.getByRole("heading", { name: "书城第29卷", exact: true }).waitFor();
    const workspace = page.locator(".workspace");
    await workspace.evaluate((element) => { element.scrollTop = element.scrollHeight; });
    await page.getByRole("heading", { name: "书城续页", exact: true }).waitFor();
    assert.equal(await page.evaluate(() => window.calls.filter((call) => call.command === "online_browse" && call.args.query.offset === 8).length), 1);
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});
before(async () => {
  server = await createServer({ root: fileURLToPath(new URL("../..", import.meta.url)), server: { host: "127.0.0.1", port: 0 } });
  await server.listen();
  url = server.resolvedUrls.local[0];
  browser = await chromium.launch({ channel: process.env.PLAYWRIGHT_CHANNEL || "chrome" });
});
test("browse channel callbacks are released even when IPC rejects before native channel construction",async()=>{
  const {page,context,errors}=await fixture();
  try {
    await page.goto(url);
    await page.getByRole("navigation",{name:"主导航"}).getByRole("button",{name:"发现",exact:true}).click();
    await page.evaluate(()=>{window.failBrowse=true;});
    const baseline=await page.evaluate(()=>window.callbackCount());
    await page.getByRole("button",{name:"书城",exact:true}).click();
    await page.getByText("Error: fixture browse failed",{exact:true}).waitFor();
    assert.equal(await page.evaluate(()=>window.callbackCount()),baseline);
    await page.getByRole("button",{name:"重试书城",exact:true}).click();
    await page.waitForTimeout(60);
    assert.equal(await page.evaluate(()=>window.callbackCount()),baseline);
    assert.deepEqual(errors,[]);
  } finally {await context.close();}
});
after(async () => { await browser?.close(); await server?.close(); });

test("rankings retain category/order and source position, retry errors and ignore stale results", async () => {
  const { page, context, errors } = await fixture();
  try {
    await page.goto(url);
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "发现", exact: true }).click();
    await page.evaluate(() => { window.failRankings = true; });
    await page.getByRole("button", { name: "排行榜", exact: true }).click();
    await page.getByText("Error: fixture ranking failed", { exact: true }).waitFor();
    assert.equal(await page.getByRole("combobox", { name: "榜单分类" }).locator('option[value="0"]').count(), 0);
    await page.evaluate(() => { window.failRankings = false; });
    await page.getByRole("button", { name: "重试排行榜", exact: true }).click();
    await page.getByRole("heading", { name: "红果高分榜", exact: true }).waitFor();
    const kindOptions = await page.getByRole("combobox", { name: "榜单类型" }).locator("option").evaluateAll((els) => els.map((el) => [el.getAttribute("value"), el.textContent]));
    assert.deepEqual(kindOptions, [
      ["high_score", "高分榜"],
      ["new_book", "新书榜"],
      ["completed", "完本榜"],
      ["chase", "追更榜"],
      ["read", "阅读榜"],
      ["popular", "人气榜"],
      ["recommend", "推荐榜"],
      ["dark_horse", "黑马榜"],
      ["hot_comment", "热评榜"],
    ]);
    const titles = await page.locator('[aria-label="红果排行榜"] .shelf-books h3').allTextContents();
    assert.deepEqual(titles.slice(0, 3), ["榜单1-high_score-0", "榜单1-high_score-1", "榜单1-high_score-2"]);
    assert.deepEqual(await page.locator('[aria-label="红果排行榜"] .trend-rank').allTextContents(), Array.from({ length: 20 }, (_, i) => String(i + 1)));
    const target = page.getByRole("button", { name: "查看《榜单1-high_score-12》详情", exact: true });
    await target.scrollIntoViewIfNeeded();
    const scroll = await page.locator(".workspace").evaluate((el) => el.scrollTop);
    await target.click();
    await page.getByRole("heading", { name: "渡江录", exact: true }).waitFor();
    await page.getByRole("button", { name: "返回排行榜", exact: true }).click();
    assert.ok(Math.abs(await page.locator(".workspace").evaluate((el) => el.scrollTop) - scroll) < 3);
    await page.getByRole("button", { name: "热搜", exact: true }).click();
    await page.getByRole("button", { name: "排行榜", exact: true }).click();
    assert.ok(Math.abs(await page.locator(".workspace").evaluate((el) => el.scrollTop) - scroll) < 3);
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "收藏", exact: true }).click();
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "发现", exact: true }).click();
    assert.ok(Math.abs(await page.locator(".workspace").evaluate((el) => el.scrollTop) - scroll) < 3);
    await page.evaluate(() => { window.pauseRankings = true; });
    await page.getByRole("combobox", { name: "榜单分类" }).selectOption("10");
    await page.waitForFunction(() => window.rankingJobs.length === 1);
    await page.getByRole("combobox", { name: "榜单类型" }).selectOption("new_book");
    await page.waitForFunction(() => window.rankingJobs.length === 2);
    await page.evaluate(() => window.rankingJobs[1]());
    await page.getByRole("heading", { name: "红果新书榜", exact: true }).waitFor();
    await page.evaluate(() => window.rankingJobs[0]());
    await page.waitForTimeout(80);
    assert.equal(await page.getByRole("heading", { name: "红果高分榜", exact: true }).count(), 0);
    await page.setViewportSize({ width: 520, height: 720 });
    await page.locator('[aria-label="红果排行榜"] .shelf-books h3').first().evaluate((el) => { el.textContent = "UnbrokenLatinTitle".repeat(15); });
    assert.ok(await page.locator(".workspace").evaluate((el) => el.scrollWidth <= el.clientWidth), "rank titles must not create inner horizontal overflow");
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
    await page.evaluate(() => { window.pauseRankings = false; });
    await page.getByRole("combobox", { name: "榜单类型" }).selectOption("popular");
    await page.getByRole("heading", { name: "红果人气榜", exact: true }).waitFor();
    await page.evaluate(() => { window.emptyRankings = true; });
    await page.getByRole("combobox", { name: "榜单类型" }).selectOption("hot_comment");
    await page.getByRole("heading", { name: "红果热评榜", exact: true }).waitFor();
    await page.getByText("该分类暂无可展示的榜单小说。", { exact: true }).waitFor();
    assert.equal(await page.getByRole("button", { name: "加载更多", exact: true }).count(), 0);
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("shelf refresh establishes baseline, retries failure and clears only the read chapter", async () => {
  const { page,context,errors } = await fixture();
  try {
    await page.evaluate(() => {
      window.fixture.books.push({ id:"100", title:"更新验收",author:"作者",pinned:true,origin:"hongguo",position:{item_id:"10",chapter_title:"旧章",scroll:1800,text_anchor:null} });
      localStorage.setItem("fixture",JSON.stringify(window.fixture));
    });
    await page.reload();
    const check = page.getByRole("button",{name:"检查《更新验收》更新",exact:true});
    await check.waitFor();
    assert.equal(await page.getByRole("button",{name:"检查《测试手记》更新",exact:true}).count(),0);
    const position = await page.evaluate(() => structuredClone(window.fixture.books.find((b) => b.id === "100").position));
    await page.evaluate(() => { window.failUpdates = true; });
    await check.click();
    await page.getByRole("alert").filter({hasText:"fixture update failed"}).waitFor();
    await page.evaluate(() => { window.failUpdates = false;window.pauseUpdates = true; });
    await page.getByRole("button",{name:"重试检查更新",exact:true}).click();
    await page.waitForFunction(() => window.updateJobs.length === 1);
    assert.equal(await check.isDisabled(),true);
    await page.evaluate(() => { window.updateJobs[0]();window.pauseUpdates = false; });
    await page.getByText("首次检查已建立目录基线。",{exact:true}).waitFor();
    await check.click();
    await page.getByText("新增 1 章未读",{exact:true}).waitFor();
    assert.deepEqual(await page.evaluate(() => window.fixture.books.find((b) => b.id === "100").position),position);
    await page.reload();
    await page.getByText("新增 1 章未读",{exact:true}).waitFor();
    await page.setViewportSize({width:520,height:720});
    assert.ok(await page.locator(".workspace").evaluate((el) => el.scrollWidth <= el.clientWidth));
    await page.getByRole("button",{name:"继续阅读《更新验收》",exact:true}).click();
    await page.getByRole("heading",{name:"第一章 雾起",exact:true}).waitFor();
    await page.getByRole("button",{name:"下一章",exact:true}).click();
    await page.getByRole("heading",{name:"第二章 归舟",exact:true}).waitFor();
    await page.getByRole("navigation",{name:"主导航"}).getByRole("button",{name:"收藏",exact:true}).click();
    assert.equal(await page.getByText("新增 1 章未读",{exact:true}).count(),0);
    assert.deepEqual(errors,[]);
  } finally { await context.close(); }
});

test("update retry also recovers a preceding failed progress save", async () => {
  const { page,context,errors } = await fixture();
  try {
    await page.evaluate(() => { window.fixture.books.push({id:"100",title:"恢复验收",author:"作者",pinned:true,origin:"hongguo",position:null}); localStorage.setItem("fixture",JSON.stringify(window.fixture)); });
    await page.reload();
    await page.getByRole("button",{name:"开始阅读《恢复验收》",exact:true}).click();
    await page.getByRole("heading",{name:"第一章 雾起",exact:true}).waitFor();
    await page.evaluate(() => { window.failWrites = true; });
    await page.locator(".workspace").evaluate((el) => {el.scrollTop=1800;el.dispatchEvent(new Event("scroll"));});
    await page.getByRole("navigation",{name:"主导航"}).getByRole("button",{name:"收藏",exact:true}).click();
    await page.getByRole("button",{name:"检查《恢复验收》更新",exact:true}).click();
    await page.getByRole("button",{name:"重试检查更新",exact:true}).waitFor();
    assert.equal(await page.evaluate(() => window.calls.filter((c) => c.command === "check_online_updates").length),0);
    await page.evaluate(() => { window.failWrites = false; });
    await page.getByRole("button",{name:"重试检查更新",exact:true}).click();
    await page.getByText("首次检查已建立目录基线。",{exact:true}).waitFor();
    assert.ok(await page.evaluate(() => window.fixture.books.find((b) => b.id === "100").position.scroll)>1000);
    assert.deepEqual(errors,[]);
  } finally { await context.close(); }
});

test("covers show image results or placeholders without blocking discovery", async () => {
  const { page, context, errors } = await fixture();
  try {
    await page.goto(url);
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "发现", exact: true }).click();
    await page.evaluate(() => { window.pauseCovers = true; });
    await page.getByRole("textbox", { name: "搜索红果小说" }).fill("渡江");
    await page.getByRole("button", { name: "搜索", exact: true }).click();
    await page.waitForFunction(() => window.coverJobs.length === 1);
    await page.getByRole("button", { name: "查看《渡江录》详情", exact: true }).click();
    await page.getByRole("heading", { name: "渡江录", exact: true }).waitFor();
    await page.evaluate(() => { window.pauseCovers = false; window.coverJobs.splice(0).forEach((finish) => finish()); });
    await page.getByRole("img", { name: "《渡江录》封面" }).waitFor();
    await page.waitForFunction(() => [...document.images].some((img) => img.complete && img.naturalWidth > 0));
    await page.getByRole("button", { name: "返回搜索结果", exact: true }).click();
    await page.getByRole("button", { name: "加载更多", exact: true }).click();
    await page.getByLabel("《远岸夜航》暂无封面").waitFor();
    await page.setViewportSize({ width: 520, height: 720 });
    assert.ok(await page.locator(".workspace").evaluate((el) => el.scrollWidth <= el.clientWidth));
    assert.deepEqual(errors, []);
    assert.ok(await page.evaluate(() => window.calls.filter((call) => call.command === "cover_image").every((call) => !('url' in call.args))));
  } finally { await context.close(); }
});

test("cover pending polling stops when hidden and resumes when visible", async () => {
  const { page, context } = await fixture();
  try {
    await page.goto(url);
    await page.evaluate(() => { window.pendingCovers = true; });
    const nav = page.getByRole("navigation", { name: "主导航" });
    await nav.getByRole("button", { name: "发现", exact: true }).click();
    await page.getByRole("textbox", { name: "搜索红果小说" }).fill("渡江");
    await page.getByRole("button", { name: "搜索", exact: true }).click();
    await page.waitForFunction(() => window.calls.some((call) => call.command === "cover_image"));
    await nav.getByRole("button", { name: "收藏", exact: true }).click();
    const before = await page.evaluate(() => window.calls.filter((call) => call.command === "cover_image").length);
    await page.waitForTimeout(1100);
    assert.equal(await page.evaluate(() => window.calls.filter((call) => call.command === "cover_image").length), before);
    await page.evaluate(() => { window.pendingCovers = false; });
    await nav.getByRole("button", { name: "发现", exact: true }).click();
    await page.getByRole("img", { name: "《渡江录》封面" }).waitFor();
  } finally { await context.close(); }
});

test("cover images work on shelf, bookstore and rankings and offscreen polling pauses", async () => {
  const { page, context } = await fixture();
  try {
    await page.goto(url);
    await page.evaluate(() => { window.fixture.books[0].cover_url = "https://example.com/cover.png"; localStorage.setItem("fixture", JSON.stringify(window.fixture)); });
    await page.reload();
    await page.getByRole("img", { name: "《测试手记》封面" }).waitFor();
    const nav = page.getByRole("navigation", { name: "主导航" });
    await nav.getByRole("button", { name: "发现", exact: true }).click();
    await page.evaluate(() => { window.coversEverywhere = true; });
    await page.getByRole("button", { name: "书城", exact: true }).click();
    await page.getByRole("img", { name: "《书城首卷》封面" }).waitFor();
    await page.evaluate(() => { window.pendingCovers = true; window.calls = []; });
    await page.getByRole("button", { name: "排行榜", exact: true }).click();
    await page.getByLabel("《榜单1-high_score-0》暂无封面").waitFor();
    await page.waitForFunction(() => window.calls.some((call) => call.command === "cover_image" && call.args.bookId === "100"));
    assert.equal(await page.evaluate(() => window.calls.filter((call) => call.command === "cover_image" && call.args.bookId === "119").length), 0);
    const workspace = page.locator(".workspace");
    await workspace.evaluate((el) => { el.scrollTop = el.scrollHeight; });
    await page.waitForFunction(() => window.calls.some((call) => call.command === "cover_image" && call.args.bookId === "119"));
    const calls = await page.evaluate(() => window.calls.filter((call) => call.command === "cover_image" && call.args.bookId === "100").length);
    await page.waitForTimeout(1100);
    assert.equal(await page.evaluate(() => window.calls.filter((call) => call.command === "cover_image" && call.args.bookId === "100").length), calls);
    await page.evaluate(() => { window.pendingCovers = false; });
    await workspace.evaluate((el) => { el.scrollTop = 0; });
    await page.getByRole("img", { name: "《榜单1-high_score-0》封面" }).waitFor();
  } finally { await context.close(); }
});

test("late cover for another book cannot replace the current detail placeholder", async () => {
  const { page, context } = await fixture();
  try {
    await page.goto(url);
    await page.evaluate(() => { window.pauseCovers = true; window.fixture.books.push({ id:"200", title:"远岸夜航", author:"林舟", pinned:false, position:null, origin:"hongguo" }); });
    await page.getByRole("navigation", { name:"主导航" }).getByRole("button", { name:"发现", exact:true }).click();
    await page.getByRole("textbox", { name:"搜索红果小说" }).fill("渡江");
    await page.getByRole("button", { name:"搜索", exact:true }).click();
    await page.waitForFunction(() => window.coverJobs.some((job) => job.bookId === "100"));
    await page.getByRole("button", { name:"加载更多", exact:true }).click();
    await page.getByRole("button", { name:"查看《远岸夜航》详情", exact:true }).click();
    await page.getByRole("heading", { name:"远岸夜航", exact:true }).waitFor();
    await page.evaluate(() => { window.coverJobs.filter((job) => job.bookId === "100").forEach((finish) => finish()); });
    await page.getByLabel("《远岸夜航》暂无封面").waitFor();
    assert.equal(await page.getByRole("img", { name:"《渡江录》封面" }).count(), 0);
  } finally { await context.close(); }
});

async function fixture(writable = true) {
  const context = await browser.newContext({ viewport: { width: 1000, height: 720 } });
  const page = await context.newPage();
  page.setDefaultTimeout(5000);
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.addInitScript(({ writable }) => {
    const text = Array.from({ length: 100 }, (_, i) => `第${i}段 甲😀乙。渡口的风吹来，一页页文字仍有自己的重量。`.repeat(3)).join("\n\n");
    const initial = { books: [{ id: "local:test", title: "测试手记", author: "本地", pinned: true, position: null, origin: "local" }], groups: [], hongguo_name: "红果", default_backup_path: "/tmp/qidu-backup.json", settings: { font_size: 22, line_height: 1.8, text_width: 720, paragraph_gap: 12, night: false, preload: true, auto_next_chapter: true, shelf_sort: 0, preload_ahead: 3 }, writable };
    window.fixture = JSON.parse(localStorage.getItem("fixture") || "null") || initial;
    window.fixture.groups ??= [];
    window.fixture.hongguo_name ??= "红果";
    window.fixture.default_backup_path ??= "/tmp/qidu-backup.json";
    window.fixture.settings.shelf_sort ??= 0;
    window.fixture.settings.read_aloud_voice ??= "xiaoxiao";
    window.fixture.settings.read_aloud_speed ??= 1;
    window.fixture.settings.read_aloud_follow ??= true;
    window.fixture.read_chapters ??= {};
    window.aiConfig = JSON.parse(localStorage.getItem("aiConfig") || "null");
    window.aiProbeConfig = null;
    window.heatmapRunning = false;
    window.heatmapSnapshotOverride = null;
    window.lastHeatmapBookId = "";
    window.summaryRecords = {};
    window.summaryRunning = false;
    window.summaryNotice = {};
    window.summaryFailed = {};
    window.holdSummary = false;
    window.failSummary = false;
    window.emptySummaryCharacters = false;
    window.lastSummaryTarget = null;
    window.readAloudSupported = true;
    window.powerActive = false;
    window.failReadAloud = "";
    window.pauseReadAloudStart = false;
    window.readAloudStartJobs = [];
    window.readAloudState = {
      supported: true,
      status: "idle",
      sleep_timer: "off",
    };
    window.backups = JSON.parse(localStorage.getItem("backups") || "{}");
    window.failImportCommit = false;
    window.failBackup = false;
    window.calls = [];
    window.fixture.books[0].bookmarks ??= [];
    window.failBookmarkWrites = false;
    window.failWrites = false;
    window.failFind = false;
    window.changedText = false;
    window.longSearch = false;
    window.longCatalog = localStorage.getItem("longCatalog") === "1";
    window.pauseFind = false;
    window.findJobs = [];
    window.failOnlineSearch = false;
    window.failOnlineBook = false;
    window.failUpdates = false;
    window.pauseUpdates = false;
    window.updateJobs = [];
    window.failClearCache = false;
    window.pauseOnlineSearch = false;
    window.onlineSearchJobs = [];
    window.failBrowse = false;
    window.pauseBrowse = false;
    window.browseJobs = [];
    window.failTrends = false;
    window.emptyTrends = false;
    window.failRankings = false;
    window.emptyRankings = false;
    window.pauseRankings = false;
    window.rankingJobs = [];
    window.pauseCovers = false;
    window.pendingCovers = false;
    window.coverJobs = [];
    window.longBrowse = false;
    window.pauseWrites = false;
    window.blockedWrites = [];
    window.releaseWrites = () => { window.pauseWrites = false; window.blockedWrites.splice(0).forEach((resolve) => resolve()); };
    window.offlineChapters = new Set();
    window.pauseOfflineChapter = false;
    window.offlineChapterJobs = [];
    window.exportedAudioChapters = new Set();
    window.existingMp3Paths = new Set();
    window.holdDownloadCancel = false;
    window.pickedExportFile = null;
    window.pickedTxtExportFile = null;
    window.pickedExportFolder = null;
    window.downloadTaskState = {
      supported_audio: true,
      default_download_dir: "/mock/Downloads",
      status: "idle",
      done: 0,
      total: 0,
      unit: "章",
      cancelling: false,
    };
    window.destroyed = false;
    const callbacks = new Map(), listeners = new Map();
    window.callbackCount=()=>callbacks.size;
    let callbackId = 0;
    window.triggerClose = async () => {
      for (const [id, handler] of [...listeners]) await callbacks.get(handler)?.({ event: "tauri://close-requested", id, payload: null });
    };
    window.isTauri = true;
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: (_, id) => listeners.delete(id) };
    window.__TAURI_INTERNALS__ = {
      metadata: { currentWindow: { label: "main" } },
      transformCallback: (callback) => { callbacks.set(++callbackId, callback); return callbackId; },
      unregisterCallback: (id) => callbacks.delete(id),
      invoke: async (command, args) => {
        window.calls.push({ command, args });
        if (command === "plugin:event|listen") { listeners.set(args.handler, args.handler); return args.handler; }
        if (command === "plugin:event|unlisten") return;
        if (command === "plugin:window|destroy") { window.destroyed = true; return; }
        if (command === "local_shelf") return structuredClone(window.fixture);
        if (command === "reading_storage_usage") return { cache_bytes: 4096, offline_bytes: 8192 };
        if (command === "set_export_directory") {
          window.fixture.settings.export_directory = args.directory;
          localStorage.setItem("fixture", JSON.stringify(window.fixture));
          return args.directory;
        }
        if (command === "ai_settings_get") return {
          ...(window.fixture.ai_config || { base_url: "", model: "", api_key: "" }),
          configured: Boolean(window.fixture.ai_config?.base_url && window.fixture.ai_config?.model),
          endpoint: window.fixture.ai_config?.base_url ? `${window.fixture.ai_config.base_url.replace(/\/+$/, "")}/chat/completions` : undefined,
        };
        if (command === "ai_settings_save") {
          const prev = window.fixture.ai_config;
          const changed =
            (prev?.base_url ?? "") !== (args.config.base_url ?? "") ||
            (prev?.model ?? "") !== (args.config.model ?? "") ||
            (prev?.api_key ?? "") !== (args.config.api_key ?? "");
          window.fixture.ai_config = structuredClone(args.config);
          localStorage.setItem("fixture", JSON.stringify(window.fixture));
          if (changed) {
            window.heatmapRunning = false;
            window.summaryRunning = false;
            window.summaryNotice = {};
            window.summaryFailed = {};
            window.lastSummaryTarget = null;
          }
          return {
            ...structuredClone(args.config),
            configured: Boolean(args.config.base_url && args.config.model),
            endpoint: `${args.config.base_url.replace(/\/+$/, "")}/chat/completions`,
          };
        }
        if (command === "ai_settings_probe") {
          window.aiProbeConfig = structuredClone(args.config);
          return "连接测试通过";
        }
        if (command === "set_chapter_read") {
          const ids = window.fixture.read_chapters[args.bookId] || [];
          window.fixture.read_chapters[args.bookId] = args.read
            ? [...new Set([...ids, args.chapterId])]
            : ids.filter((id) => id !== args.chapterId);
          if (!window.fixture.read_chapters[args.bookId].length) delete window.fixture.read_chapters[args.bookId];
          localStorage.setItem("fixture", JSON.stringify(window.fixture));
          return true;
        }
        if (command === "heatmap_state" || command === "heatmap_start") {
          window.lastHeatmapBookId = args.bookId;
          if (window.heatmapSnapshotOverride && !window.holdHeatmap) return structuredClone(window.heatmapSnapshotOverride);
          const catalog = args.bookId === "100"
            ? [{ id: "10", title: "第一章 雾起" }, { id: "11", title: "第二章 归舟" }]
            : [{ id: "local-chapter:0", title: "第一章 起点" }, { id: "local-chapter:1", title: "第二章 渡口" }, ...(window.threeChapters ? [{ id: "local-chapter:2", title: "第三章 远行" }] : [])];
          const read = window.fixture.read_chapters[args.bookId] || [];
          const configured = Boolean(window.fixture.ai_config?.base_url && window.fixture.ai_config?.model);
          const started = command === "heatmap_start" && !window.holdHeatmap;
          if (command === "heatmap_start") window.heatmapRunning = Boolean(window.holdHeatmap);
          return {
            book_id: args.bookId,
            configured,
            endpoint: configured ? `${window.fixture.ai_config.base_url.replace(/\/+$/, "")}/chat/completions` : undefined,
            running: window.heatmapRunning,
            completed: started ? read.length : 0,
            skipped: 0,
            failed: 0,
            chapters: catalog.map((item) => ({
              ...item,
              is_read: read.includes(item.id),
              status: !read.includes(item.id) ? "unread" : started ? "rated" : "pending",
              ...(started && read.includes(item.id) ? { score: 3 } : {}),
            })),
          };
        }
        if (command === "heatmap_cancel") {
          window.heatmapRunning = false;
          const config = window.fixture.ai_config;
          const read = window.fixture.read_chapters[window.lastHeatmapBookId] || [];
          const catalog = [{ id: "local-chapter:0", title: "第一章 起点" }, { id: "local-chapter:1", title: "第二章 渡口" }, ...(window.threeChapters ? [{ id: "local-chapter:2", title: "第三章 远行" }] : [])];
          return {
            book_id: window.lastHeatmapBookId,
            configured: Boolean(config?.base_url && config?.model),
            endpoint: config?.base_url ? `${config.base_url.replace(/\/+$/, "")}/chat/completions` : undefined,
            running: false,
            completed: 0,
            skipped: 0,
            failed: 0,
            notice: "已取消；已发送的请求无法撤回",
            chapters: catalog.map((item) => ({ ...item, is_read: read.includes(item.id), status: read.includes(item.id) ? "pending" : "unread" })),
          };
        }
        if (command === "heatmap_shutdown") return;
        if (command === "chapter_summary_state" || command === "chapter_summary_start") {
          const config = window.fixture.ai_config;
          const baseUrl = config?.base_url?.trim().replace(/\/+$/, "") ?? "";
          const model = config?.model?.trim() ?? "";
          const configured = Boolean(baseUrl && model);
          const catalog = args.bookId === "100"
            ? [
                { id: "10", title: "第一章 雾起" },
                { id: "11", title: "第二章 归舟" },
              ]
            : [
                { id: "local-chapter:0", title: "第一章 起点" },
                { id: "local-chapter:1", title: "第二章 渡口" },
                ...(window.threeChapters ? [{ id: "local-chapter:2", title: "第三章 远行" }] : []),
              ];
          const found = catalog.find((item) => item.id === args.chapterId) ?? { id: args.chapterId, title: args.chapterId };
          if (!configured) {
            return {
              book_id: args.bookId,
              chapter_id: found.id,
              chapter_title: found.title,
              configured: false,
              running: false,
              status: "unconfigured",
            };
          }
          const endpoint = `${baseUrl}/chat/completions`;
          const cacheKey = `${args.bookId}/${found.id}/${baseUrl}/${model}`;
          const targetKey = `${args.bookId}/${found.id}`;
          if (command === "chapter_summary_start") {
            window.lastSummaryTarget = { bookId: args.bookId, chapterId: found.id };
            if (!args.force && window.summaryRecords[cacheKey]) {
              window.summaryRunning = false;
            } else if (window.holdSummary) {
              window.summaryRunning = true;
              delete window.summaryNotice[targetKey];
              delete window.summaryFailed[targetKey];
            } else if (window.failSummary) {
              window.summaryRunning = false;
              window.summaryFailed[targetKey] = true;
              window.summaryNotice[targetKey] = "模型服务连接失败";
            } else {
              window.summaryRunning = false;
              delete window.summaryFailed[targetKey];
              delete window.summaryNotice[targetKey];
              window.summaryRecords[cacheKey] = {
                pacing: found.id === "local-chapter:0" ? "climax" : found.id === "local-chapter:1" ? "plot" : "setup",
                headline: `${found.title}：沈砚夜探渡口暗桩`,
                events: ["沈砚提空书箱走下石阶", "青竹伞客三声梆子试探"],
                characters: window.emptySummaryCharacters
                  ? []
                  : [{ name: "沈砚", action: "以空书箱试探江面暗哨" }],
              };
            }
          }
          const summary = window.summaryRecords[cacheKey];
          const isCurrentTarget =
            window.lastSummaryTarget?.bookId === args.bookId &&
            window.lastSummaryTarget?.chapterId === found.id;
          const running = Boolean(isCurrentTarget && window.summaryRunning);
          const status = running
            ? "running"
            : window.summaryFailed[targetKey]
              ? "failed"
              : "ready";
          return {
            book_id: args.bookId,
            chapter_id: found.id,
            chapter_title: found.title,
            configured: true,
            endpoint,
            running,
            status,
            ...(window.summaryNotice[targetKey] ? { notice: window.summaryNotice[targetKey] } : {}),
            ...(summary ? { summary: structuredClone(summary) } : {}),
          };
        }
        if (command === "chapter_summary_cancel") {
          const wasRunning = window.summaryRunning;
          window.summaryRunning = false;
          const target = window.lastSummaryTarget;
          if (!target) return null;
          const targetKey = `${target.bookId}/${target.chapterId}`;
          delete window.summaryFailed[targetKey];
          if (wasRunning) {
            window.summaryNotice[targetKey] = "已取消；已发送的请求无法撤回";
          } else {
            delete window.summaryNotice[targetKey];
          }
          const config = window.fixture.ai_config;
          const baseUrl = config?.base_url?.trim().replace(/\/+$/, "") ?? "";
          const model = config?.model?.trim() ?? "";
          const configured = Boolean(baseUrl && model);
          const cacheKey = `${target.bookId}/${target.chapterId}/${baseUrl}/${model}`;
          const catalog = target.bookId === "100"
            ? [
                { id: "10", title: "第一章 雾起" },
                { id: "11", title: "第二章 归舟" },
              ]
            : [
                { id: "local-chapter:0", title: "第一章 起点" },
                { id: "local-chapter:1", title: "第二章 渡口" },
                ...(window.threeChapters ? [{ id: "local-chapter:2", title: "第三章 远行" }] : []),
              ];
          const chapterTitle = catalog.find((item) => item.id === target.chapterId)?.title ?? target.chapterId;
          return {
            book_id: target.bookId,
            chapter_id: target.chapterId,
            chapter_title: chapterTitle,
            configured,
            endpoint: configured ? `${baseUrl}/chat/completions` : undefined,
            running: false,
            status: configured ? "ready" : "unconfigured",
            ...(window.summaryNotice[targetKey] ? { notice: window.summaryNotice[targetKey] } : {}),
            ...(configured && window.summaryRecords[cacheKey]
              ? { summary: structuredClone(window.summaryRecords[cacheKey]) }
              : {}),
          };
        }
        if (command === "cover_image") {
          if (window.pendingCovers) return { state: "pending" };
          const reply = args.bookId === "200" ? { state: "missing" } : { state: "ready", data_url: "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVQIHWP4z8DwHwAFgAI/ScLbtAAAAABJRU5ErkJggg==" };
          if (window.pauseCovers) return new Promise((resolve) => { const finish = () => resolve(reply); finish.bookId = args.bookId; window.coverJobs.push(finish); });
          return reply;
        }
        if (command === "cancel_local_find") return;
        if (command === "local_find") {
          if (window.failFind) throw new Error("fixture search failed");
          const query = args.query.trim(), hits = [];
          const currentText = window.changedText ? text.replaceAll("第20段", "第XX段") : text;
          const online = args.bookId === "100";
          for (let chapter = 0; chapter < (online ? 1 : 2); chapter++) {
            let cursor = 0;
            for (;;) {
              const start = currentText.indexOf(query, cursor);
              if (start < 0 || !query) break;
              hits.push({ chapter_id: online ? "11" : `local-chapter:${chapter}`, chapter_title: online ? "第二章 归舟" : chapter ? "第二章 渡口" : "第一章 起点", start: new TextEncoder().encode(currentText.slice(0, start)).length, end: new TextEncoder().encode(currentText.slice(0, start + query.length)).length, excerpt: query });
              cursor = start + query.length;
            }
          }
          const report = { total: 2, scanned: online ? 1 : 2, truncated: hits.length > 200, hits: hits.slice(0, 200) };
          if (window.pauseFind) return new Promise((resolve) => window.findJobs.push(() => resolve(report)));
          return report;
        }
        if (command === "local_bookmarks") return structuredClone(window.fixture.books.find((item) => item.id === args.bookId)?.bookmarks ?? []);
        if (command === "edit_local_bookmark") {
          if (window.failBookmarkWrites) throw new Error("fixture bookmark disk full");
          const book = window.fixture.books.find((item) => item.id === args.bookId);
          let marks = book.bookmarks ?? [];
          const same = (mark) => mark.item_id === args.position.item_id && JSON.stringify(mark.text_anchor) === JSON.stringify(args.position.text_anchor);
          if (args.remove) marks = marks.filter((mark) => !same(mark));
          else if (!marks.some(same)) marks.push(args.position);
          book.bookmarks = marks.slice(-200);
          localStorage.setItem("fixture", JSON.stringify(window.fixture));
          return structuredClone(book.bookmarks);
        }
        if (command === "local_chapter") {
          const book = window.fixture.books.find((item) => item.id === args.bookId);
          if (!book) throw new Error("书库中没有找到这本书");
          const position = book.position;
          const id = args.chapterId || position?.item_id || "local-chapter:0";
          const body = window.shortChapter ? "合成短章节。" : (window.changedText ? text.replaceAll("第20段", "第XX段") : text);
          const catalog = window.longCatalog
            ? Array.from({ length: 500 }, (_, index) => ({ id: `local-chapter:${index}`, title: `第${index + 1}章 ${index === 499 ? "远行" : "起点"}` }))
            : [{ id: "local-chapter:0", title: "第一章 起点" }, { id: "local-chapter:1", title: "第二章 渡口" }];
          if (!window.longCatalog && window.threeChapters) catalog.push({ id: "local-chapter:2", title: "第三章 远行" });
          return { book_id: book.id, book_title: book.title, chapter_id: id, chapter_text: body, is_read: (window.fixture.read_chapters[book.id] || []).includes(id), catalog, position: position?.item_id === id ? position : null, origin: "local" };
        }
        if (command === "online_search") {
          if (!writable) throw new Error("尚未连接预览书库");
          if (window.failOnlineSearch) throw new Error("fixture online search failed");
          const query = args.query.trim();
          const page = query === "无结果"
            ? { query, books: [], next_offset: 0, search_id: "", has_more: false }
            : window.longSearch && query === "长搜索" && args.offset
              ? { query, books: [{ id: "399", title: "长搜索续页", author: "林舟", description: "续页小说", status: "完结", rating: "8.8 分", category: "悬疑", words: "180000", reads: "8000" }], next_offset: 6, search_id: "sid-long-2", has_more: false }
              : window.longSearch && query === "长搜索"
                ? { query, books: Array.from({ length: 30 }, (_, index) => ({ id: String(300 + index), title: `长搜索第${index + 1}本`, author: "林舟", description: "首屏小说", status: "连载中", rating: "9.1 分", category: "悬疑", words: "320000", reads: "12000" })), next_offset: 3, search_id: "sid-long-1", has_more: true }
            : args.offset
              ? { query, books: [{ id: "200", title: "远岸夜航", author: "林舟", description: "第二页小说", status: "完结", rating: "8.8 分", category: "悬疑", words: "180000", reads: "8000" }], next_offset: 4, search_id: "sid-2", has_more: false }
              : { query, books: [{ id: "100", title: "渡江录", author: "林舟", description: "山雨欲来风满楼", status: "连载中", rating: "9.1 分", category: "悬疑", words: "320000", reads: "12000" }], next_offset: 3, search_id: "sid-1", has_more: true };
          for (const book of page.books) book.cover_url = "https://example.com/cover.png";
          if (window.pauseOnlineSearch) return new Promise((resolve) => window.onlineSearchJobs.push(() => resolve(page)));
          return page;
        }
        if (command === "online_discovery_options") return [{ id: 0, label: "全部" }, { id: 1, label: "都市" }, { id: 10, label: "悬疑" }];
        if (command === "online_rankings") {
          if (window.failRankings) throw new Error("fixture ranking failed");
          const query = args.query;
          const rankTitles = {
            high_score: "红果高分榜",
            new_book: "红果新书榜",
            completed: "红果完本榜",
            chase: "红果追更榜",
            read: "红果阅读榜",
            popular: "红果人气榜",
            recommend: "红果推荐榜",
            dark_horse: "红果黑马榜",
            hot_comment: "红果热评榜",
          };
          const result = { query, title: rankTitles[query.kind] ?? "红果高分榜", description: "来自红果分类榜单", total: 30,
            books: window.emptyRankings ? [] : Array.from({ length: 20 }, (_, i) => ({ id: String(100 + i), title: `榜单${query.category_id}-${query.kind}-${i}`, author: "林舟", description: "榜单小说", status: "连载中", rating: "9.1 分", category: "悬疑" })) };
          if (window.coversEverywhere) for (const book of result.books) book.cover_url = "https://example.com/cover.png";
          if (window.pauseRankings) return new Promise((resolve) => window.rankingJobs.push(() => resolve(result)));
          return result;
        }
        if (command === "online_browse") {
          if (window.failBrowse) throw new Error("fixture browse failed");
          const query = args.query;
          const card = (id, title) => ({ id, title, author: "林舟", description: "来自分类书城", status: "连载中", rating: "9.1 分", category: "悬疑", words: "320000", reads: "12000" });
          const result = { query, books: query.offset ? [card("100", "书城首卷"), card("200", "书城次卷")] : [card("100", `书城${query.category_id === 10 ? "悬疑" : query.category_id === 1 ? "都市" : "首卷"}`)], next_offset: query.offset + 8, has_more: query.offset === 0, sub_categories: query.category_id ? [{id:0,label:"全部"},{id:538,label:"同人"}] : [] };
          if (window.longBrowse) result.books = query.offset
            ? [card("130", "书城续页")]
            : Array.from({ length: 30 }, (_, i) => card(String(100 + i), `书城第${i}卷`));
          if (window.coversEverywhere) for (const book of result.books) book.cover_url = "https://example.com/cover.png";
          if (window.pauseBrowse) return new Promise((resolve,reject) => {
            const finish=()=>resolve(result);
            let index=0;
            finish.progress=(progress)=>{ if(args.onProgress) callbacks.get(args.onProgress.id)?.({index:index++,message:{query,...progress}}); };
            finish.fail=()=>reject(new Error("fixture partial browse failed"));
            window.browseJobs.push(finish);
          });
          return result;
        }
        if (command === "online_trends") {
          if (window.failTrends) throw new Error("fixture trends failed");
          return window.emptyTrends ? [] : [{ title: "男生热搜", entries: [{ keyword: "修仙", heat: "9万" }, { keyword: "渡江", heat: "8万" }] }, { title: "女生热搜", entries: [] }];
        }
        if (command === "online_book") {
          if (window.failOnlineBook) throw new Error("fixture online book failed");
          let book = window.fixture.books.find((item) => item.id === args.bookId);
          if (!book) {
            book = { id: args.bookId, title: "渡江录", author: "林舟", pinned: false, position: null, origin: "hongguo" };
            window.fixture.books.push(book);
            localStorage.setItem("fixture", JSON.stringify(window.fixture));
          }
          book.cover_url = "https://example.com/cover.png";
          return { id: book.id, title: book.title, author: book.author, pinned: book.pinned, position: structuredClone(book.position), catalog: [{ id: "10", title: "第一章 雾起" }, { id: "11", title: "第二章 归舟" }], card: { id: book.id, title: book.title, author: book.author, description: "山雨欲来风满楼", status: "连载中", rating: "9.1 分", category: "悬疑", words: "320000", reads: "12000", cover_url: book.cover_url } };
        }
        if (command === "check_online_updates") {
          if (window.pauseUpdates) await new Promise((resolve) => window.updateJobs.push(resolve));
          if (window.failUpdates) throw new Error("fixture update failed");
          const book = window.fixture.books.find((item) => item.id === args.bookId);
          const baseline = !book.catalog_ids;
          book.catalog_ids = baseline ? ["10"] : ["10","11"];
          book.unread_updates = baseline ? [] : ["11"];
          localStorage.setItem("fixture",JSON.stringify(window.fixture));
          return { book_id:book.id,baseline,unread:book.unread_updates.length,unread_ids:book.unread_updates };
        }
        if (command === "clear_online_cache") {
          if (!writable) throw new Error("尚未连接预览书库");
          if (window.failClearCache) throw new Error("fixture clear cache failed");
          return;
        }
        if (command === "online_pin") {
          const book = window.fixture.books.find((item) => item.id === args.bookId);
          book.pinned = args.pinned;
          localStorage.setItem("fixture", JSON.stringify(window.fixture));
          return book.pinned;
        }
        if (command === "online_chapter") {
          const book = window.fixture.books.find((item) => item.id === args.bookId) || { position: null };
          const id = args.chapterId || book.position?.item_id || "10";
          window.lastOnlineChapterPreload = window.fixture.settings.preload;
          return { book_id: args.bookId, book_title: "渡江录", chapter_id: id, chapter_text: window.changedText ? text.replaceAll("第20段", "第XX段") : text, is_read: (window.fixture.read_chapters[args.bookId] || []).includes(id), catalog: [{ id: "10", title: "第一章 雾起" }, { id: "11", title: "第二章 归舟" }], position: book.position?.item_id === id ? structuredClone(book.position) : null, origin: "hongguo" };
        }
        if (command === "shelf_pin_book") {
          if (window.failWrites) throw new Error("fixture disk full");
          const book = window.fixture.books.find((item) => item.id === args.bookId);
          book.pinned = args.pinned;
          localStorage.setItem("fixture", JSON.stringify(window.fixture));
          return book.pinned;
        }
        if (command === "shelf_remove_book") {
          window.fixture.books = window.fixture.books.filter((item) => item.id !== args.bookId);
          localStorage.setItem("fixture", JSON.stringify(window.fixture));
          return;
        }
        if (command === "shelf_clear_unpinned") {
          window.fixture.books = window.fixture.books.filter((item) => item.pinned);
          localStorage.setItem("fixture", JSON.stringify(window.fixture));
          return;
        }
        if (command === "shelf_create_group") {
          const name = args.name.trim();
          if (!name || name === "所有分组" || name === "未分组" || window.fixture.groups.includes(name)) throw new Error("无效或重复的分组名");
          window.fixture.groups.push(name);
          localStorage.setItem("fixture", JSON.stringify(window.fixture));
          return structuredClone(window.fixture.groups);
        }
        if (command === "shelf_rename_group") {
          const name = args.name.trim();
          const idx = window.fixture.groups.indexOf(args.old);
          if (idx < 0 || !name) throw new Error("分组重命名失败");
          window.fixture.groups[idx] = name;
          for (const book of window.fixture.books) if (book.group === args.old) book.group = name;
          localStorage.setItem("fixture", JSON.stringify(window.fixture));
          return structuredClone(window.fixture.groups);
        }
        if (command === "shelf_delete_group") {
          window.fixture.groups = window.fixture.groups.filter((g) => g !== args.name);
          for (const book of window.fixture.books) if (book.group === args.name) delete book.group;
          localStorage.setItem("fixture", JSON.stringify(window.fixture));
          return structuredClone(window.fixture.groups);
        }
        if (command === "shelf_move_book_group") {
          const book = window.fixture.books.find((item) => item.id === args.bookId);
          if (args.group) book.group = args.group; else delete book.group;
          localStorage.setItem("fixture", JSON.stringify(window.fixture));
          return;
        }
        if (command === "prepare_local_import") {
          if (args.request.pick_file && window.cancelPicker) return { state: "cancelled" };
          window.importTicket = (window.importTicket || 0) + 1;
          const reply = { state: "ready", ticket: window.importTicket, title: args.request.url ? "远岸新书" : "本地导入样书", author: "佚名", chapters: 2, format: "epub" };
          if (window.pausePrepareImport) return new Promise((resolve) => { window.prepareImportJobs = window.prepareImportJobs || []; window.prepareImportJobs.push(() => resolve(reply)); });
          return reply;
        }
        if (command === "commit_local_import") {
          if (window.failImportCommit) throw new Error("书架保存失败，请检查权限后重试");
          const id = "local:imported";
          let existing = window.fixture.books.find((item) => item.id === id);
          if (!existing) {
            existing = { id, title: args.title.trim(), author: "佚名", pinned: true, position: null, origin: "local" };
            window.fixture.books.push(existing);
          } else {
            existing.pinned = true;
          }
          localStorage.setItem("fixture", JSON.stringify(window.fixture));
          return { book_id: id, title: existing.title };
        }
        if (command === "cancel_local_import") return;
        if (command === "prepare_source_config") return "红果精简源";
        if (command === "save_source_name") {
          const name = args.name.trim();
          if (!name) throw new Error("显示名应为 1–80 个字符");
          window.fixture.hongguo_name = name;
          localStorage.setItem("fixture", JSON.stringify(window.fixture));
          return name;
        }
        if (command === "export_library_backup") {
          if (window.failBackup) throw new Error("导出失败，请检查路径与权限");
          window.backups[args.path.trim()] = structuredClone(window.fixture);
          localStorage.setItem("backups", JSON.stringify(window.backups));
          return;
        }
        if (command === "restore_library_backup") {
          const saved = window.backups[args.path.trim()];
          if (!saved || window.failBackup) throw new Error("恢复失败，原记录保持不变");
          window.fixture = structuredClone(saved);
          window.readAloudState = { supported: window.readAloudSupported, status: "idle", sleep_timer: "off" };
          localStorage.setItem("fixture", JSON.stringify(window.fixture));
          return;
        }
        if (command === "read_aloud_options") {
          return {
            supported: window.readAloudSupported,
            voices: [
              { id: "xiaoxiao", label: "晓晓 · 女声" },
              { id: "xiaoyi", label: "晓伊 · 女声" },
              { id: "yunxi", label: "云希 · 男声" },
              { id: "yunjian", label: "云健 · 男声" },
              { id: "yunxia", label: "云夏 · 男声" },
              { id: "yunyang", label: "云扬 · 男声" },
            ],
          };
        }
        if (command === "read_aloud_state") {
          return structuredClone(window.readAloudState);
        }
        if (command === "read_aloud_start") {
          window.readAloudGeneration = (window.readAloudGeneration ?? 0) + 1;
          const ticket = window.readAloudGeneration;
          const runStart = () => {
            if (ticket !== window.readAloudGeneration) {
              return structuredClone(window.readAloudState);
            }
            const { book_id, chapter_id, anchor, voice } = args.request;
            if (window.failReadAloud) {
              window.readAloudState = { supported: window.readAloudSupported, status: "idle", sleep_timer: "off", error: window.failReadAloud };
              return structuredClone(window.readAloudState);
            }
            const body = window.shortChapter ? "合成短章节。" : (window.changedText ? text.replaceAll("第20段", "第XX段") : text);
            const encoder = new TextEncoder();
            const bytes = encoder.encode(body);
            let start = Math.min(anchor, bytes.length);
            while (start > 0 && bytes[start - 1] !== 10) start--;
            while (start < bytes.length && bytes[start] === 10) start++;
            let end = start;
            while (end < bytes.length && bytes[end] !== 10) end++;
            window.lastReadAloudVoice = voice ?? window.fixture.settings.read_aloud_voice;
            window.readAloudState = {
              supported: window.readAloudSupported,
              status: "playing",
              book_id,
              chapter_id,
              active_range: { start, end },
              sleep_timer: "off",
            };
            return structuredClone(window.readAloudState);
          };
          if (window.pauseReadAloudStart) {
            return new Promise((resolve) => window.readAloudStartJobs.push(() => resolve(runStart())));
          }
          return runStart();
        }
        if (command === "read_aloud_toggle_pause") {
          if (window.readAloudState.status === "playing") window.readAloudState.status = "paused";
          else if (window.readAloudState.status === "paused") window.readAloudState.status = "playing";
          return structuredClone(window.readAloudState);
        }
        if (command === "read_aloud_set_voice") {
          window.lastReadAloudVoice = args.voice;
          return structuredClone(window.readAloudState);
        }
        if (command === "read_aloud_set_speed") {
          window.lastReadAloudSpeed = args.speed;
          return structuredClone(window.readAloudState);
        }
        if (command === "power_state") return { supported: true, active: window.powerActive };
        if (command === "power_set_active") {
          window.powerActive = args.active;
          (window.powerTransitions ??= []).push(args.active);
          return { supported: true, active: window.powerActive };
        }
        if (command === "read_aloud_set_sleep_timer") {
          window.readAloudState.sleep_timer = args.timer;
          window.readAloudState.sleep_remaining_secs =
            args.timer === "minutes15" ? 900 : args.timer === "minutes30" ? 1800 : undefined;
          return structuredClone(window.readAloudState);
        }
        if (command === "read_aloud_stop") {
          window.readAloudGeneration = (window.readAloudGeneration ?? 0) + 1;
          window.readAloudState = { supported: window.readAloudSupported, status: "idle", sleep_timer: "off" };
          return structuredClone(window.readAloudState);
        }
        if (command === "download_task_state") {
          return structuredClone(window.downloadTaskState);
        }
        if (command === "start_txt_export") {
          if (window.failTxtExport) throw new Error("文件已存在，请换一个文件名");
          window.downloadTaskState = { ...window.downloadTaskState, status: window.runningTxtExport ? "running" : "finished", kind: "txt_export", message: "TXT 已导出", output_path: args.request.path, total: 2, done: window.runningTxtExport ? 1 : 2 };
          return structuredClone(window.downloadTaskState);
        }
        if (command === "download_offline_chapter") {
          const run = () => {
            const { book_id, chapter_id, origin } = args.request;
            if (origin !== "hongguo") throw new Error("本地书籍正文已保存在本地，无需离线下载");
            if (window.failOfflineChapter) throw new Error(window.failOfflineChapter);
            window.offlineChapters.add(`${book_id}:${chapter_id}`);
            return "本章正文已下载，可从书架离线阅读。";
          };
          if (window.pauseOfflineChapter) {
            return new Promise((resolve, reject) => {
              window.offlineChapterJobs.push(() => {
                try { resolve(run()); } catch (e) { reject(e); }
              });
            });
          }
          return run();
        }
        if (command === "start_chapter_audio_export") {
          if (window.downloadTaskState.status === "running") {
            throw new Error("已有正在进行的下载或导出任务，请等待完成或先取消");
          }
          const { book_id, chapter_id, path, voice } = args.request;
          const finalPath = path.trim().toLowerCase().endsWith(".mp3") ? path.trim() : `${path.trim()}.mp3`;
          if (window.existingMp3Paths.has(finalPath)) {
            throw new Error("文件已存在，请换一个文件名");
          }
          window.downloadTaskState = {
            supported_audio: true,
            default_download_dir: "/mock/Downloads",
            status: "running",
            kind: "chapter_audio",
            book_id,
            book_title: book_id === "100" ? "雾港长信" : "测试手记",
            chapter_id,
            chapter_title: chapter_id === "10" ? "第一章 夜航" : "第一章 起点",
            voice: voice ?? window.fixture.settings.read_aloud_voice,
            done: 0,
            total: 0,
            unit: "段",
            cancelling: false,
            output_path: finalPath,
          };
          return structuredClone(window.downloadTaskState);
        }
        if (command === "start_book_text_download") {
          if (window.pauseStartBookText) {
            await new Promise((resolve) => {
              (window.startBookTextJobs ??= []).push(resolve);
            });
          }
          if (window.downloadTaskState.status === "running") {
            throw new Error("已有正在进行的下载或导出任务，请等待完成或先取消");
          }
          const { book_id, origin } = args.request;
          if (origin !== "hongguo") throw new Error("本地书籍正文已保存在本地，无需离线下载");
          const completed = ["10", "11"].filter((id) => window.offlineChapters.has(`${book_id}:${id}`)).length;
          window.downloadTaskState = {
            supported_audio: true,
            default_download_dir: "/mock/Downloads",
            status: "running",
            kind: "book_text",
            book_id,
            book_title: "雾港长信",
            done: completed,
            total: 2,
            unit: "章",
            cancelling: false,
          };
          return structuredClone(window.downloadTaskState);
        }
        if (command === "start_book_audio_export") {
          if (window.downloadTaskState.status === "running") {
            throw new Error("已有正在进行的下载或导出任务，请等待完成或先取消");
          }
          const { book_id, folder, voice } = args.request;
          const chosenVoice = voice ?? window.fixture.settings.read_aloud_voice;
          const completed = [0, 1].filter((idx) => window.exportedAudioChapters.has(`${book_id}:${folder.trim()}:${chosenVoice}:${idx}`)).length;
          window.downloadTaskState = {
            supported_audio: true,
            default_download_dir: "/mock/Downloads",
            status: "running",
            kind: "book_audio",
            book_id,
            book_title: book_id === "100" ? "雾港长信" : "测试手记",
            voice: chosenVoice,
            done: completed,
            total: 2,
            unit: "章",
            cancelling: false,
            output_path: `${folder.trim().replace(/\/+$/, "")}/栖读 - ${book_id === "100" ? "雾港长信" : "测试手记"} - ${chosenVoice}`,
          };
          return structuredClone(window.downloadTaskState);
        }
        if (command === "download_task_cancel") {
          if (window.downloadTaskState.status === "running") {
            if (window.holdDownloadCancel) {
              window.downloadTaskState.cancelling = true;
            } else {
              window.downloadTaskState = {
                ...window.downloadTaskState,
                status: "cancelled",
                cancelling: false,
                output_path: undefined,
                error: window.downloadTaskState.kind === "txt_export" ? "任务已取消，未生成 TXT 文件。" : window.downloadTaskState.kind === "chapter_audio" ? "已取消导出" : "任务已取消，已完成的章节已保留。",
              };
            }
          }
          return structuredClone(window.downloadTaskState);
        }
        if (command === "download_task_dismiss") {
          if (window.downloadTaskState.status !== "running") {
            window.downloadTaskState = {
              supported_audio: true,
              default_download_dir: "/mock/Downloads",
              status: "idle",
              done: 0,
              total: 0,
              unit: "章",
              cancelling: false,
            };
          }
          return structuredClone(window.downloadTaskState);
        }
        if (command === "download_task_shutdown") {
          if (window.downloadTaskState.status === "running") {
            window.downloadTaskState = {
              ...window.downloadTaskState,
              status: "cancelled",
              cancelling: false,
              output_path: undefined,
              error: window.downloadTaskState.kind === "chapter_audio" ? "已取消导出" : "任务已取消，已完成的章节已保留。",
            };
          }
          return structuredClone(window.downloadTaskState);
        }
        if (command === "pick_audio_export_file") return window.pickedExportFile;
        if (command === "pick_audio_export_folder") return window.pickedExportFolder;
        if (command === "pick_txt_export_file") return window.pickedTxtExportFile;
        if (command === "observe_reader_activity") {
          (window.observedActivities ??= []).push(structuredClone(args.request));
          return;
        }
        if (command === "reading_stats_flush") {
          window.readingStatsFlushCount = (window.readingStatsFlushCount ?? 0) + 1;
          return;
        }
        if (command === "reading_weekly_report") {
          if (window.failWeeklyReport) throw new Error("fixture weekly report failed");
          const previous = Boolean(args?.previousWeek);
          if (previous) {
            return structuredClone(window.mockPreviousWeekReport ?? {
              previous_week: true,
              start_date: "2026-11-23",
              end_date: "2026-11-29",
              active_days: 2,
              reading_ms: 45_000,
              listening_ms: 3_900_000,
              total_ms: 3_945_000,
              reading_label: "不到 1 分钟",
              listening_label: "1 小时 5 分钟",
              total_label: "1 小时 5 分钟",
              days: [
                { weekday: "周一", date: "2026-11-23", date_mm_dd: "11-23", reading_ms: 45_000, listening_ms: 0, total_ms: 45_000, total_label: "不到 1 分钟" },
                { weekday: "周二", date: "2026-11-24", date_mm_dd: "11-24", reading_ms: 0, listening_ms: 3_900_000, total_ms: 3_900_000, total_label: "1 小时 5 分钟" },
                { weekday: "周三", date: "2026-11-25", date_mm_dd: "11-25", reading_ms: 0, listening_ms: 0, total_ms: 0, total_label: "0 分钟" },
                { weekday: "周四", date: "2026-11-26", date_mm_dd: "11-26", reading_ms: 0, listening_ms: 0, total_ms: 0, total_label: "0 分钟" },
                { weekday: "周五", date: "2026-11-27", date_mm_dd: "11-27", reading_ms: 0, listening_ms: 0, total_ms: 0, total_label: "0 分钟" },
                { weekday: "周六", date: "2026-11-28", date_mm_dd: "11-28", reading_ms: 0, listening_ms: 0, total_ms: 0, total_label: "0 分钟" },
                { weekday: "周日", date: "2026-11-29", date_mm_dd: "11-29", reading_ms: 0, listening_ms: 0, total_ms: 0, total_label: "0 分钟" },
              ],
              books: [
                { book_id: "removed-1", title: "上周已移除的书", reading_ms: 0, listening_ms: 3_900_000, total_ms: 3_900_000, total_label: "1 小时 5 分钟" },
                { book_id: "local:test", title: "测试手记", reading_ms: 45_000, listening_ms: 0, total_ms: 45_000, total_label: "不到 1 分钟" },
              ],
            });
          }
          return structuredClone(window.mockCurrentWeekReport ?? {
            previous_week: false,
            start_date: "2026-11-30",
            end_date: "2026-12-06",
            active_days: 0,
            reading_ms: 0,
            listening_ms: 0,
            total_ms: 0,
            reading_label: "0 分钟",
            listening_label: "0 分钟",
            total_label: "0 分钟",
            days: [
              { weekday: "周一", date: "2026-11-30", date_mm_dd: "11-30", reading_ms: 0, listening_ms: 0, total_ms: 0, total_label: "0 分钟" },
              { weekday: "周二", date: "2026-12-01", date_mm_dd: "12-01", reading_ms: 0, listening_ms: 0, total_ms: 0, total_label: "0 分钟" },
              { weekday: "周三", date: "2026-12-02", date_mm_dd: "12-02", reading_ms: 0, listening_ms: 0, total_ms: 0, total_label: "0 分钟" },
              { weekday: "周四", date: "2026-12-03", date_mm_dd: "12-03", reading_ms: 0, listening_ms: 0, total_ms: 0, total_label: "0 分钟" },
              { weekday: "周五", date: "2026-12-04", date_mm_dd: "12-04", reading_ms: 0, listening_ms: 0, total_ms: 0, total_label: "0 分钟" },
              { weekday: "周六", date: "2026-12-05", date_mm_dd: "12-05", reading_ms: 0, listening_ms: 0, total_ms: 0, total_label: "0 分钟" },
              { weekday: "周日", date: "2026-12-06", date_mm_dd: "12-06", reading_ms: 0, listening_ms: 0, total_ms: 0, total_label: "0 分钟" },
            ],
            books: [],
          });
        }
        if (command.startsWith("save_")) {
          if (window.pauseWrites) await new Promise((resolve) => window.blockedWrites.push(resolve));
          if (window.failWrites) throw new Error("fixture disk full");
          if (command === "save_local_position" || command === "save_online_position") {
            const index = window.fixture.books.findIndex((item) => item.id === args.bookId);
            if (index >= 0) {
              const [book] = window.fixture.books.splice(index, 1);
              book.position = args.position;
              book.unread_updates = (book.unread_updates ?? []).filter((id) => id !== args.position.item_id);
              window.fixture.books.unshift(book);
            }
          }
          else Object.assign(window.fixture.settings, args.settings);
          localStorage.setItem("fixture", JSON.stringify(window.fixture));
          return;
        }
        throw new Error(`Unexpected command: ${command}`);
      },
    };
  }, { writable });
  await page.goto(url);
  await page.waitForLoadState("networkidle");
  return { context, page, errors };
}

async function openBook(page) {
  await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "收藏", exact: true }).click();
  try { await page.getByRole("button", { name: /开始阅读|继续阅读/ }).click(); }
  catch (error) { console.error(await page.locator("body").innerText(), await page.evaluate(() => calls)); throw error; }
  await page.getByRole("heading", { name: /第一章 起点|第二章 渡口/ }).waitFor();
}

test("normal startup opens the existing shelf and discovery needs no preview-directory instructions", async () => {
  const { context, page, errors } = await fixture();
  try {
    await page.getByRole("heading", { name: "我的收藏", exact: true }).waitFor({ timeout: 3000 });
    assert.equal(await page.getByRole("button", { name: /开始阅读|继续阅读/ }).count(), 1);
    await page.getByRole("button", { name: "发现", exact: true }).click();
    assert.doesNotMatch(await page.locator("body").innerText(), /QIDU_PREVIEW_LIBRARY_DIR|独立副本/);
    await page.getByRole("textbox", { name: "搜索红果小说" }).fill("小说");
    assert.equal(await page.getByRole("button", { name: "搜索", exact: true }).isDisabled(), false);
    await page.getByRole("button", { name: "书城", exact: true }).click();
    await page.getByRole("heading", { name: "书城首卷", exact: true }).waitFor();
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("shelf shows online word counts and missing local counts", async () => {
  const { context, page } = await fixture();
  try {
    await page.evaluate(() => {
      fixture.books.push({ id: "100", title: "渡江录", author: "林舟", pinned: true, position: null, origin: "hongguo", words: "320000" });
      localStorage.setItem("fixture", JSON.stringify(fixture));
    });
    await page.reload();
    const online = page.locator(".shelf-books li").filter({ has: page.getByRole("heading", { name: "渡江录" }) });
    const local = page.locator(".shelf-books li").filter({ has: page.getByRole("heading", { name: "测试手记" }) });
    await online.getByText(/32 万字/).waitFor();
    await local.getByText(/字数暂无/).waitFor();
  } finally { await context.close(); }
});

test("discovery book cards retain legacy metadata and cover proportions", async () => {
  const { context, page, errors } = await fixture();
  try {
    await page.getByRole("button", { name: "发现", exact: true }).click();
    await page.getByLabel("搜索红果小说").fill("渡江录");
    await page.getByRole("button", { name: "搜索", exact: true }).click();
    const searchCard = page.locator(".discover-books li").first();
    await searchCard.getByRole("heading", { name: "渡江录", exact: true }).waitFor();
    await searchCard.getByText("近14天阅读人数：12000", { exact: true }).waitFor();
    const cover = await searchCard.locator(".book-cover").boundingBox();
    assert.equal(Math.round(cover.width), 96);
    assert.equal(Math.round(cover.height), 144);

    await page.getByRole("navigation", { name: "红果发现入口" }).getByRole("button", { name: "书城", exact: true }).click();
    const browseCard = page.locator(".discover-books li").first();
    await browseCard.getByText("近14天阅读人数：12000", { exact: true }).waitFor();
    assert.equal(await browseCard.getByRole("heading", { name: "书城首卷", exact: true }).count(), 1);

    await page.getByRole("navigation", { name: "红果发现入口" }).getByRole("button", { name: "排行榜", exact: true }).click();
    const rankingCard = page.locator(".discover-books li").first();
    await rankingCard.getByText("近14天阅读人数：暂无数据", { exact: true }).waitFor();
    assert.equal(await rankingCard.getByRole("heading", { name: "榜单1-high_score-0", exact: true }).count(), 1);
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("opening the chapter catalog selects and scrolls the current deep chapter into view", async () => {
  const { context, page, errors } = await fixture();
  try {
    await page.evaluate(() => {
      localStorage.setItem("longCatalog", "1");
      window.fixture.books[0].position = { item_id: "local-chapter:499", chapter_title: "第500章 远行", scroll: 0 };
      localStorage.setItem("fixture", JSON.stringify(window.fixture));
    });
    await page.reload();
    assert.equal(await page.evaluate(() => window.fixture.books[0].position?.item_id), "local-chapter:499");
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "收藏", exact: true }).click();
    await page.getByRole("button", { name: /继续阅读/ }).click();
    await page.getByRole("heading", { name: "第500章 远行", exact: true }).waitFor();
    await page.getByRole("button", { name: "目录", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "目录", exact: true });
    const selected = dialog.locator('button[aria-current="true"]');
    await selected.getByText("第500章 远行", { exact: true }).waitFor();
    const catalogGeometry = await page.evaluate(() => {
      const list = document.querySelector(".catalog-panel ol");
      const row = list?.querySelector('button[aria-current="true"]');
      if (!list || !row) return null;
      const listRect = list.getBoundingClientRect();
      const rowRect = row.getBoundingClientRect();
      return { scrollTop: list.scrollTop, scrollHeight: list.scrollHeight, listTop: listRect.top, listBottom: listRect.bottom, rowTop: rowRect.top, rowBottom: rowRect.bottom };
    });
    assert.ok(catalogGeometry && catalogGeometry.rowTop >= catalogGeometry.listTop && catalogGeometry.rowBottom <= catalogGeometry.listBottom, JSON.stringify(catalogGeometry));
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("scrolling upward at the top opens the previous chapter but does nothing at the first chapter", async () => {
  const { context, page, errors } = await fixture();
  try {
    await page.evaluate(() => { window.shortChapter = true; window.threeChapters = true; });
    await openBook(page);
    await page.mouse.move(400, 350);
    await page.mouse.wheel(0, -120);
    await page.waitForTimeout(80);
    assert.equal(await page.getByRole("heading", { name: "第一章 起点", exact: true }).count(), 1);

    await page.getByRole("button", { name: "下一章", exact: true }).click();
    await page.getByRole("heading", { name: "第二章 渡口", exact: true }).waitFor();
    await page.mouse.wheel(0, -120);
    await page.getByRole("heading", { name: "第一章 起点", exact: true }).waitFor();
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("bookstore filters, exact-page retry, stale replies and detail return preserve discovery context", async () => {
  const { context, page, errors } = await fixture();
  try {
    await page.getByRole("button", { name: "发现", exact: true }).click();
    await page.getByRole("button", { name: "书城", exact: true }).click();
    await page.getByRole("heading", { name: "书城首卷", exact: true }).waitFor();
    await page.getByText("全部分类为本地聚合，不是全站排行榜。", { exact: true }).waitFor();
    await page.evaluate(() => { window.failBrowse = true; });
    await page.getByRole("button", { name: "加载更多书籍", exact: true }).click();
    await page.getByRole("alert").filter({ hasText: "fixture browse failed" }).waitFor();
    assert.equal(await page.getByRole("heading", { name: "书城首卷", exact: true }).count(), 1);
    await page.evaluate(() => { window.failBrowse = false; });
    await page.getByRole("button", { name: "重试书城", exact: true }).click();
    await page.getByRole("heading", { name: "书城次卷", exact: true }).waitFor();
    assert.equal(await page.getByRole("heading", { name: "书城首卷", exact: true }).count(), 1);
    const calls = await page.evaluate(() => window.calls.filter((c) => c.command === "online_browse").map((c) => c.args.query.offset));
    assert.deepEqual(calls, [0, 8, 8]);
    await page.evaluate(() => { window.pauseBrowse = true; });
    await page.getByRole("combobox", { name: "小说分类" }).selectOption("1");
    await page.waitForFunction(() => browseJobs.length === 1);
    await page.evaluate(() => { window.pauseBrowse = false; });
    await page.getByRole("combobox", { name: "小说分类" }).selectOption("10");
    await page.evaluate(() => browseJobs.shift()());
    await page.getByRole("heading", { name: "书城悬疑", exact: true }).waitFor();
    assert.equal(await page.getByRole("heading", { name: "书城都市", exact: true }).count(), 0);
    assert.deepEqual(
      await page.getByRole("combobox", { name: "连载状态" }).locator("option").evaluateAll((els) => els.map((el) => [el.getAttribute("value"), el.textContent])),
      [["2", "全部"], ["1", "连载中"], ["0", "已完结"], ["3", "今日更新"]]
    );
    assert.deepEqual(
      await page.getByRole("combobox", { name: "排序方式" }).locator("option").evaluateAll((els) => els.map((el) => [el.getAttribute("value"), el.textContent])),
      [["24", "热门"], ["0", "综合"], ["76", "最新"], ["12", "评分"]]
    );
    assert.deepEqual(
      await page.getByRole("combobox", { name: "字数范围" }).locator("option").evaluateAll((els) => els.map((el) => [el.getAttribute("value"), el.textContent])),
      [["0", "全部字数"], ["1", "100万字以下"], ["2", "100–300万字"], ["3", "300万字以上"]]
    );
    await page.getByRole("combobox", { name: "连载状态" }).selectOption("0");
    await page.getByRole("combobox", { name: "排序方式" }).selectOption("76");
    await page.getByRole("combobox", { name: "字数范围" }).selectOption("2");
    await page.waitForFunction(() => window.calls.some((c) => c.command === "online_browse" && c.args.query.completed && !c.args.query.hot && c.args.query.book_status === 0 && c.args.query.sort_by === 76 && c.args.query.word_type === 2 && c.args.query.offset === 0));
    await page.getByRole("button", { name: "查看《书城悬疑》详情", exact: true }).click();
    await page.getByRole("button", { name: "开始阅读", exact: true }).waitFor();
    await page.getByRole("button", { name: "返回书城", exact: true }).click();
    assert.equal(await page.getByRole("combobox", { name: "小说分类" }).inputValue(), "10");
    assert.equal(await page.getByRole("combobox", { name: "连载状态" }).inputValue(), "0");
    assert.equal(await page.getByRole("combobox", { name: "排序方式" }).inputValue(), "76");
    assert.equal(await page.getByRole("combobox", { name: "字数范围" }).inputValue(), "2");
    await page.getByRole("button", { name: "小说搜索", exact: true }).click();
    await page.getByRole("textbox", { name: "搜索红果小说" }).fill("渡江");
    await page.getByRole("textbox", { name: "搜索红果小说" }).press("Enter");
    await page.getByRole("heading", { name: "渡江录", exact: true }).waitFor();
    await page.getByRole("button", { name: "书城", exact: true }).click();
    await page.getByRole("heading", { name: "书城悬疑", exact: true }).waitFor();
    await page.getByRole("button", { name: "收藏", exact: true }).click();
    await page.getByRole("button", { name: "发现", exact: true }).click();
    assert.equal(await page.getByRole("combobox", { name: "小说分类" }).inputValue(), "10");
    await page.setViewportSize({ width: 520, height: 720 });
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("bookstore applies server subcategory and preserves it when paging", async () => {
  const { context, page, errors } = await fixture();
  try {
    await page.getByRole("button", { name: "发现", exact: true }).click();
    await page.getByRole("button", { name: "书城", exact: true }).click();
    await page.getByRole("heading", { name: "书城首卷", exact: true }).waitFor();
    await page.getByRole("combobox", { name: "小说分类" }).selectOption("10");
    await page.getByRole("combobox", { name: "子分类" }).selectOption("538", { timeout: 3000 });
    await page.waitForFunction(() => window.calls.some(c => c.command === "online_browse" && c.args.query.sub_category_id === 538 && c.args.query.offset === 0));
    await page.getByRole("button", { name: "加载更多书籍", exact: true }).click();
    await page.waitForFunction(() => window.calls.some(c => c.command === "online_browse" && c.args.query.sub_category_id === 538 && c.args.query.offset === 8));
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("discovery shows word counts in list and detail", async () => {
  const { context, page, errors } = await fixture();
  try {
    await page.getByRole("button", { name: "发现", exact: true }).click();
    await page.getByRole("button", { name: "书城", exact: true }).click();
    await page.getByRole("heading", { name: "书城首卷", exact: true }).waitFor();
    await page.getByText("32 万字", { exact: true }).first().waitFor({ timeout: 3000 });
    await page.getByRole("button", { name: "查看《书城首卷》详情" }).click();
    await page.locator(".online-detail").getByText(/32 万字/).waitFor({ timeout: 3000 });
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("trends retry, refresh, empty response and keyword selection use actual search", async () => {
  const { context, page, errors } = await fixture();
  try {
    await page.getByRole("button", { name: "发现", exact: true }).click();
    await page.evaluate(() => { window.failTrends = true; });
    await page.getByRole("button", { name: "热搜", exact: true }).click();
    await page.getByRole("alert").filter({ hasText: "fixture trends failed" }).waitFor();
    await page.evaluate(() => { window.failTrends = false; });
    await page.getByRole("button", { name: "重试热搜", exact: true }).click();
    const keyword = page.getByRole("button", { name: "搜索热词：修仙", exact: true });
    await keyword.waitFor();
    await page.getByText("9万", { exact: true }).waitFor();
    await keyword.click();
    await page.getByRole("heading", { name: "渡江录", exact: true }).waitFor();
    assert.equal(await page.getByRole("textbox", { name: "搜索红果小说" }).inputValue(), "修仙");
    await page.getByRole("button", { name: "热搜", exact: true }).click();
    await keyword.waitFor();
    await page.evaluate(() => { window.emptyTrends = true; });
    await page.getByRole("button", { name: "刷新热搜", exact: true }).click();
    await page.getByText("暂无热搜词。", { exact: true }).waitFor();
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
  const disconnected = await fixture(false);
  try {
    await disconnected.page.getByRole("button", { name: "发现", exact: true }).click();
    await disconnected.page.getByRole("button", { name: "书城", exact: true }).click();
    await disconnected.page.getByRole("button", { name: "热搜", exact: true }).click();
    assert.deepEqual(await disconnected.page.evaluate(() => window.calls.filter((c) => ["online_browse", "online_trends"].includes(c.command))), []);
  } finally { await disconnected.context.close(); }
});

test("bookstore restores source scroll after detail, section and scene changes", async () => {
  const { context, page, errors } = await fixture();
  try {
    await page.evaluate(() => { window.longBrowse = true; });
    await page.getByRole("button", { name: "发现", exact: true }).click();
    await page.getByRole("button", { name: "书城", exact: true }).click();
    const target = page.getByRole("button", { name: "查看《书城第12卷》详情", exact: true });
    await target.scrollIntoViewIfNeeded();
    const position = await page.locator(".workspace").evaluate((e) => e.scrollTop);
    assert.ok(position > 600);
    await target.click();
    await page.getByRole("button", { name: "开始阅读", exact: true }).waitFor();
    await page.getByRole("button", { name: "返回书城", exact: true }).click();
    assert.ok(Math.abs(await page.locator(".workspace").evaluate((e) => e.scrollTop) - position) < 2, "return from detail restores source position");
    await page.getByRole("button", { name: "热搜", exact: true }).click();
    await page.getByRole("button", { name: "书城", exact: true }).click();
    assert.ok(Math.abs(await page.locator(".workspace").evaluate((e) => e.scrollTop) - position) < 2, "section switch restores source position");
    await page.getByRole("button", { name: "收藏", exact: true }).click();
    await page.getByRole("button", { name: "发现", exact: true }).click();
    assert.ok(Math.abs(await page.locator(".workspace").evaluate((e) => e.scrollTop) - position) < 2, "scene switch restores source position");
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("rapid aggregate filter changes dispatch one request at a time and coalesce the latest continuation context", async () => {
  const { context, page, errors } = await fixture();
  try {
    await page.getByRole("button", { name: "发现", exact: true }).click();
    await page.getByRole("button", { name: "书城", exact: true }).click();
    await page.getByRole("heading", { name: "书城首卷", exact: true }).waitFor();
    await page.evaluate(() => { window.pauseBrowse = true; });
    await page.getByRole("combobox", { name: "连载状态" }).selectOption("1");
    await page.waitForFunction(() => window.browseJobs.length === 1);
    await page.getByRole("combobox", { name: "排序方式" }).selectOption("12");
    await page.getByRole("combobox", { name: "字数范围" }).selectOption("3");
    await page.getByRole("combobox", { name: "连载状态" }).selectOption("3");
    assert.equal(await page.evaluate(() => window.browseJobs.length), 1, "never queue competing stateful browse jobs behind the non-FIFO worker lock");
    await page.evaluate(() => { window.pauseBrowse = false; window.browseJobs.shift()(); });
    await page.getByRole("heading", { name: "书城首卷", exact: true }).waitFor();
    const calls = await page.evaluate(() => window.calls.filter((c) => c.command === "online_browse").map((c) => c.args.query));
    assert.equal(calls.length, 3, "intermediate filter combination is coalesced");
    assert.deepEqual(calls[2], { category_id: 0, sub_category_id: 0, completed: false, hot: false, offset: 0, book_status: 3, sort_by: 12, word_type: 3 });
    await page.getByRole("button", { name: "加载更多书籍", exact: true }).click();
    await page.getByRole("heading", { name: "书城次卷", exact: true }).waitFor();
    assert.deepEqual(await page.evaluate(() => window.calls.filter((c) => c.command === "online_browse").at(-1).args.query), { category_id: 0, sub_category_id: 0, completed: false, hot: false, offset: 8, book_status: 3, sort_by: 12, word_type: 3 });
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("chapter find wraps Unicode matches without changing paragraph text or progress anchors", async () => {
  const { context, page, errors } = await fixture();
  try {
    await openBook(page);
    const body = await page.locator(".chapter-text").innerHTML();
    await page.keyboard.press("ControlOrMeta+f");
    const input = page.getByRole("textbox", { name: "查找正文" });
    await input.fill("第20段 甲😀乙。");
    await input.press("Enter");
    await page.getByText("找到 3 处，当前第 1 处", { exact: true }).waitFor();
    assert.ok(await page.locator(".workspace").evaluate((e) => e.scrollTop) > 500);
    await page.locator("[data-find-highlight]").first().waitFor();
    const marker = await page.locator("[data-find-highlight]").first().boundingBox();
    const viewport = await page.locator(".workspace").boundingBox();
    assert.ok(marker && viewport && Math.abs(marker.y - viewport.y) < 10, `highlight ${JSON.stringify(marker)} should align with viewport ${JSON.stringify(viewport)}`);
    assert.equal(await page.locator(".chapter-text").innerHTML(), body);
    await input.press("Shift+Enter");
    await page.getByText("找到 3 处，当前第 3 处", { exact: true }).waitFor();
    await page.getByRole("button", { name: "下一处", exact: true }).click();
    await page.getByText("找到 3 处，当前第 1 处", { exact: true }).waitFor();
    await input.fill("绝不匹配");
    await input.press("Enter");
    await page.getByText("本章没有匹配文字", { exact: true }).waitFor();
    assert.equal(await page.locator("[data-find-highlight]").count(), 0);
    await input.fill("第21段 甲😀乙。");
    await input.press("Enter");
    await page.getByRole("button", { name: "关闭查找", exact: true }).click();
    assert.equal(await page.locator("[data-find-highlight]").count(), 0);
    const position = await page.locator(".workspace").evaluate((e) => e.scrollTop);
    await page.getByRole("button", { name: "收藏", exact: true }).click();
    await page.getByRole("button", { name: "沉浸阅读", exact: true }).click();
    await page.getByRole("heading", { name: "第一章 起点" }).waitFor();
    const restored = await page.locator(".workspace").evaluate((e) => e.scrollTop);
    assert.ok(Math.abs(restored - position) < 2, `restored ${restored}, expected ${position}, saves ${JSON.stringify(await page.evaluate(() => calls.filter(({command}) => command === 'save_local_position').slice(-4)))}`);
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("book find handles errors, late results, cancellation and cross-chapter jumps", async () => {
  const { context, page, errors } = await fixture();
  try {
    await openBook(page);
    await page.getByRole("button", { name: "查找", exact: true }).click();
    await page.getByRole("button", { name: "跨章节", exact: true }).click();
    const input = page.getByRole("textbox", { name: "查找正文" });
    await input.fill("第20段 甲😀乙。");
    await page.evaluate(() => { window.failFind = true; });
    await input.press("Enter");
    await page.getByRole("alert").filter({ hasText: "fixture search failed" }).waitFor();
    await page.evaluate(() => { window.failFind = false; window.pauseFind = true; });
    await page.getByRole("button", { name: "搜索", exact: true }).click();
    await page.waitForFunction(() => findJobs.length === 1);
    await input.fill("绝不匹配");
    await page.evaluate(() => { window.findJobs.shift()(); window.pauseFind = false; });
    assert.equal(await page.getByRole("button", { name: /第二章 渡口 ·/ }).count(), 0);
    await input.press("Enter");
    await page.getByText("已搜索的章节中没有匹配。", { exact: true }).waitFor();
    await input.fill("第20段 甲😀乙。");
    await page.evaluate(() => { window.pauseFind = true; });
    await input.press("Enter");
    await page.waitForFunction(() => findJobs.length === 1);
    await page.getByRole("button", { name: "取消搜索", exact: true }).click();
    await page.evaluate(() => { window.findJobs.shift()(); window.pauseFind = false; });
    await page.getByText("搜索已取消", { exact: true }).waitFor();
    await input.press("Enter");
    await page.getByRole("button", { name: /第二章 渡口 ·/ }).first().click();
    await page.getByRole("heading", { name: "第二章 渡口" }).waitFor();
    await page.locator("[data-find-highlight]").first().waitFor();
    assert.ok(await page.locator(".workspace").evaluate((e) => e.scrollTop) > 500);
    await page.setViewportSize({ width: 520, height: 720 });
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
    await page.evaluate(() => { window.changedText = true; });
    await page.getByRole("button", { name: /第一章 起点 ·/ }).first().click();
    await page.getByRole("alert").filter({ hasText: "章节正文已变化，请重新查找。" }).waitFor();
    await page.getByRole("heading", { name: "第一章 起点", exact: true }).waitFor();
    assert.equal(await page.locator("[data-find-highlight]").count(), 0);
    await input.fill("第21段");
    await input.press("Enter");
    await page.getByRole("button", { name: /第二章 渡口 ·/ }).first().click();
    await page.getByRole("heading", { name: "第二章 渡口", exact: true }).waitFor();
    await page.locator("[data-find-highlight]").first().waitFor();
    await page.keyboard.press("ArrowLeft");
    await page.getByRole("heading", { name: "第一章 起点", exact: true }).waitFor();
    await page.keyboard.press("ArrowRight");
    await page.getByRole("heading", { name: "第二章 渡口", exact: true }).waitFor();
    assert.equal(await page.locator("[data-find-highlight]").count(), 0, "manual chapter navigation must not replay old find targets");
    await input.fill("甲😀乙。");
    await input.press("Enter");
    await page.getByText("仅显示前 200 处匹配。", { exact: true }).waitFor();
    assert.equal(await page.locator(".find-results li").count(), 200);
    await page.getByRole("button", { name: "关闭查找", exact: true }).click();
    await page.locator(".workspace").evaluate((element) => { element.scrollTop = 3200; });
    await page.getByRole("button", { name: "查找", exact: true }).click();
    assert.ok(Math.abs(await page.locator(".workspace").evaluate((element) => element.scrollTop) - 3200) < 2, "reopening find must not replay the previous cross-chapter jump");
    assert.equal(await page.locator("[data-find-highlight]").count(), 0);
    await input.press("Escape");
    assert.equal(await page.getByRole("button", { name: "查找", exact: true }).evaluate((element) => element === document.activeElement), true);
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("find highlights follow heading-only resize and Escape closes from a jumped chapter", async () => {
  const { context, page, errors } = await fixture();
  try {
    await openBook(page);
    await page.getByRole("button", { name: "查找", exact: true }).click();
    const input = page.getByRole("textbox", { name: "查找正文" });
    await input.fill("第20段");
    await input.press("Enter");
    const geometry = () => page.evaluate(() => {
      const paragraph = [...document.querySelectorAll(".chapter-text p")].find((p) => p.textContent.includes("第20段"));
      const range = document.createRange(), start = paragraph.textContent.indexOf("第20段");
      range.setStart(paragraph.firstChild, start); range.setEnd(paragraph.firstChild, start + "第20段".length);
      const target = range.getClientRects()[0], marker = document.querySelector("[data-find-highlight]").getBoundingClientRect();
      return { drift: Math.abs(target.top - marker.top), width: document.querySelector(".chapter-text").getBoundingClientRect().width };
    });
    const before = await geometry();
    assert.ok(before.drift < 1);
    await page.setViewportSize({ width: 800, height: 720 });
    await page.evaluate(() => new Promise(requestAnimationFrame));
    const after = await geometry();
    assert.equal(before.width, after.width, "only the responsive heading should move, without body reflow");
    assert.ok(after.drift < 1, `highlight drifted ${after.drift}px when only heading geometry changed`);
    await page.getByRole("button", { name: "目录", exact: true }).click();
    await page.getByRole("dialog", { name: "目录", exact: true }).waitFor();
    await page.keyboard.press("Escape");
    await page.getByRole("dialog", { name: "目录", exact: true }).waitFor({ state: "hidden" });
    assert.equal(await input.isVisible(), true, "modal Escape must not close find underneath");
    await page.getByRole("button", { name: "排版", exact: true }).click();
    await page.getByRole("slider", { name: "字号", exact: true }).waitFor();
    await page.keyboard.press("Escape");
    await page.getByRole("slider", { name: "字号", exact: true }).waitFor({ state: "hidden" });
    assert.equal(await input.isVisible(), true, "popover Escape must not close find underneath");
    await page.getByRole("button", { name: "跨章节", exact: true }).click();
    await input.press("Enter");
    await page.getByRole("button", { name: /第二章 渡口 ·/ }).first().click();
    await page.getByRole("heading", { name: "第二章 渡口", exact: true }).waitFor();
    await page.keyboard.press("Escape");
    await input.waitFor({ state: "hidden" });
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("TXT export offers chapter and whole book with editable default paths", async () => {
  const { context, page, errors } = await fixture();
  try {
    await openBook(page);
    await page.getByRole("button", { name: "下载", exact: true }).click();
    await page.getByRole("button", { name: "导出本章 TXT" }).click();
    const dialog = page.getByRole("dialog", { name: "导出本章 TXT" });
    const path = dialog.getByLabel("TXT 保存路径");
    assert.match(await path.inputValue(), /第一章 起点\.txt$/);
    await path.fill("/tmp/one.txt");
    await dialog.getByRole("button", { name: "开始导出" }).click();
    await page.getByText("TXT 已导出", { exact: true }).waitFor();
    assert.equal(await page.evaluate(() => calls.find(c => c.command === "start_txt_export").args.request.chapter_id), "local-chapter:0");
    await page.getByRole("button", { name: "下载", exact: true }).click();
    await page.getByRole("button", { name: "导出整本 TXT" }).click();
    const bookDialog = page.getByRole("dialog", { name: "导出整本 TXT" });
    assert.match(await bookDialog.getByLabel("TXT 保存路径").inputValue(), /测试手记\.txt$/);
    await bookDialog.getByRole("button", { name: "开始导出" }).click();
    await page.waitForFunction(() => calls.filter(c => c.command === "start_txt_export").length === 2);
    assert.equal(await page.evaluate(() => calls.filter(c => c.command === "start_txt_export")[1].args.request.chapter_id), null);
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("TXT export chooses a native save path while preserving manual paths and cancellation", async () => {
  const { context, page, errors } = await fixture();
  try {
    await openBook(page);
    await page.getByRole("button", { name: "下载", exact: true }).click();
    await page.getByRole("button", { name: "导出本章 TXT", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "导出本章 TXT" });
    const path = dialog.getByLabel("TXT 保存路径");
    const suggested = await path.inputValue();
    await page.evaluate(() => { window.pickedTxtExportFile = "/mock/Downloads/选中的.txt"; });
    await dialog.getByRole("button", { name: "浏览…" }).click();
    assert.equal(await path.inputValue(), "/mock/Downloads/选中的.txt");
    await page.evaluate(() => { window.pickedTxtExportFile = null; });
    await dialog.getByRole("button", { name: "浏览…" }).click();
    assert.equal(await path.inputValue(), "/mock/Downloads/选中的.txt", "cancelling the native chooser keeps the current path");
    await path.fill(suggested);
    await path.fill("/manual/chapter.txt");
    await dialog.getByRole("button", { name: "开始导出" }).click();
    await page.getByText("TXT 已导出", { exact: true }).waitFor();
    assert.equal(await page.evaluate(() => calls.findLast((call) => call.command === "start_txt_export").args.request.path), "/manual/chapter.txt");
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("TXT export displays start errors and running cancellation", async () => {
  const { context, page, errors } = await fixture();
  try {
    await openBook(page);
    await page.evaluate(() => { window.failTxtExport = true; });
    await page.getByRole("button", { name: "下载", exact: true }).click();
    await page.getByRole("button", { name: "导出整本 TXT" }).click();
    const dialog = page.getByRole("dialog", { name: "导出整本 TXT" });
    await dialog.getByRole("button", { name: "开始导出" }).click();
    await dialog.getByRole("alert").getByText("文件已存在，请换一个文件名").waitFor();
    await page.evaluate(() => { window.failTxtExport = false; window.runningTxtExport = true; });
    await dialog.getByRole("button", { name: "开始导出" }).click();
    await page.getByText("1 / 2 章", { exact: false }).waitFor();
    await page.getByRole("button", { name: "取消任务" }).click();
    await page.getByRole("alert").getByText("任务已取消，未生成 TXT 文件。").waitFor();
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("application management shows storage, saves export directory and opens existing tools", async () => {
  const { context, page, errors } = await fixture();
  try {
    await page.getByRole("button", { name: "应用管理" }).click();
    const dialog = page.getByRole("dialog", { name: "应用管理" });
    await dialog.getByText("临时阅读缓存：4.0 KiB").waitFor();
    await dialog.getByText("离线正文：8.0 KiB").waitFor();
    await dialog.getByLabel("默认导出目录").fill("/tmp/qidu-export");
    await dialog.getByRole("button", { name: "保存目录" }).click();
    await dialog.getByText("导出目录已保存").waitFor();
    await page.reload();
    await page.getByRole("button", { name: "应用管理" }).click();
    assert.equal(await dialog.getByLabel("默认导出目录").inputValue(), "/tmp/qidu-export");
    await dialog.getByRole("button", { name: "关闭应用管理" }).click();
    await openBook(page);
    await page.getByRole("button", { name: "下载", exact: true }).click();
    await page.getByRole("button", { name: "导出本章听书 MP3" }).click();
    assert.match(await page.getByLabel("保存到（完整路径）").inputValue(), /^\/tmp\/qidu-export\//);
    await page.getByRole("button", { name: "取消", exact: true }).click();
    await page.getByRole("button", { name: "下载", exact: true }).click();
    await page.getByRole("button", { name: "导出本章 TXT" }).click();
    assert.match(await page.getByLabel("TXT 保存路径").inputValue(), /^\/tmp\/qidu-export\//);
    await page.getByRole("button", { name: "取消", exact: true }).click();
    await page.getByRole("button", { name: "收藏", exact: true }).click();
    await page.getByRole("button", { name: "应用管理" }).click();
    await dialog.getByRole("button", { name: "备份与恢复" }).click();
    await page.getByRole("dialog", { name: "备份与恢复" }).waitFor();
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("reader toolbar keeps navigation and scroll controls visible across narrow viewport boundaries", async () => {
  const { context, page, errors } = await fixture();
  try {
    await openBook(page);
    for (const state of ["off", "running", "paused"]) {
      if (state === "running") await page.getByRole("button", { name: "自动滚动", exact: true }).click();
      if (state === "paused") await page.getByRole("button", { name: "暂停自动滚动", exact: true }).click();
      for (const width of [480, 500, 501, 520, 660, 661, 800, 801, 1024]) {
        await page.setViewportSize({ width, height: 720 });
        const layout = await page.evaluate(() => ({
          width: document.documentElement.scrollWidth,
          tracks: getComputedStyle(document.querySelector(".toolbar")).gridTemplateColumns,
          controls: [...document.querySelector(".toolbar").children].map(el => `${el.className}:${el.scrollWidth}/${el.clientWidth}`),
        }));
        assert.ok(layout.width <= width, `${state} document overflow at ${width}px: ${JSON.stringify(layout)}`);
        assert.equal(await page.locator(".toolbar").evaluate(el => el.scrollWidth <= el.clientWidth), true, `${state} toolbar overflow at ${width}px`);
        assert.equal(await page.locator(".toolbar").evaluate(el => [...el.querySelectorAll("button, input")].every(control => {
          const rect = control.getBoundingClientRect();
          return rect.left >= 0 && rect.right <= innerWidth && rect.bottom <= el.getBoundingClientRect().bottom;
        })), true, `${state} clipped controls at ${width}px`);
      }
    }
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("automatic reading scroll advances chapters, pauses on interaction, and remembers speed", async () => {
  const { context, page, errors } = await fixture();
  try {
    await openBook(page);
    await page.getByRole("button", { name: "自动滚动", exact: true }).click();
    const speed = page.getByRole("slider", { name: "自动滚动速度" });
    await page.setViewportSize({ width: 480, height: 720 });
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
    await page.setViewportSize({ width: 1000, height: 720 });
    await speed.fill("100");
    await page.waitForFunction(() => fixture.settings.auto_scroll_speed === 100);
    const workspace = page.locator(".workspace");
    const start = await workspace.evaluate(el => el.scrollTop);
    await page.waitForFunction(initial => document.querySelector(".workspace").scrollTop > initial + 5, start);
    await workspace.hover();
    await page.mouse.wheel(0, -20);
    await page.getByRole("button", { name: "继续自动滚动" }).waitFor();
    await page.getByRole("button", { name: "继续自动滚动" }).click();
    await workspace.evaluate(el => { el.scrollTop = el.scrollHeight - el.clientHeight - 2; });
    await page.getByRole("heading", { name: "第二章 渡口", exact: true }).waitFor();
    await page.getByRole("button", { name: "暂停自动滚动" }).waitFor();
    await page.getByRole("button", { name: "排版" }).click();
    await page.getByRole("button", { name: "继续自动滚动" }).waitFor();
    await page.keyboard.press("Escape");
    await page.getByRole("button", { name: "继续自动滚动" }).click();
    await workspace.evaluate(el => { el.scrollTop = el.scrollHeight - el.clientHeight - 2; });
    await page.getByRole("button", { name: "继续自动滚动" }).waitFor();
    await page.reload();
    await openBook(page);
    await page.getByRole("button", { name: "自动滚动", exact: true }).click();
    assert.equal(await page.getByRole("slider", { name: "自动滚动速度" }).inputValue(), "100");
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("reading appearance applies immediately and survives reload", async () => {
  const { context, page, errors } = await fixture();
  try {
    await openBook(page);
    await page.getByRole("button", { name: "排版" }).click();
    await page.getByLabel("阅读主题").selectOption("green");
    await page.getByLabel("阅读字体").selectOption("sans");
    await page.getByLabel("正文对齐").selectOption("justify");
    await page.getByLabel("首行缩进").check();
    await page.getByRole("slider", { name: "阅读亮度" }).fill("70");
    assert.equal(await page.locator(".workspace").getAttribute("data-reading-theme"), "green");
    assert.equal(await page.locator(".local-text").evaluate(el => getComputedStyle(el).textAlign), "justify");
    assert.match(await page.locator(".local-text").evaluate(el => getComputedStyle(el).fontFamily), /PingFang SC/);
    assert.equal(await page.locator(".local-text p").first().evaluate(el => parseFloat(getComputedStyle(el).textIndent) / parseFloat(getComputedStyle(el).fontSize)), 2);
    await page.waitForFunction(() => fixture.settings.reading_brightness === 70);
    await page.reload();
    await openBook(page);
    assert.equal(await page.locator(".workspace").getAttribute("data-reading-theme"), "green");
    assert.equal(await page.locator(".local-text").evaluate(el => getComputedStyle(el).textAlign), "justify");
    assert.equal(await page.locator(".workspace").evaluate(el => getComputedStyle(el).filter), "brightness(0.7)");
    const lightColor = await page.locator(".workspace").evaluate(el => getComputedStyle(el).backgroundColor);
    await page.getByRole("button", { name: "夜间模式" }).click();
    assert.notEqual(await page.locator(".workspace").evaluate(el => getComputedStyle(el).backgroundColor), lightColor);
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("scroll, immediate navigation, re-opening, preferences and failed close preserve the latest snapshot", async () => {
  const { context, page, errors } = await fixture();
  try {
    assert.equal(await page.evaluate(() => calls.some(({ command }) => command.startsWith("save_"))), false, "initial shelf loading must not write defaults");
    await openBook(page);
    await page.locator(".workspace").evaluate((element) => { element.scrollTop = 1800; });
    await page.waitForFunction(() => fixture.books[0].position?.text_anchor?.[0] > 100);
    const position = await page.evaluate(() => structuredClone(fixture.books[0].position));
    const scroll = await page.locator(".workspace").evaluate((element) => element.scrollTop);
    await page.getByRole("button", { name: "收藏", exact: true }).click();
    await page.getByRole("button", { name: "沉浸阅读", exact: true }).click();
    await page.getByRole("heading", { name: "第一章 起点" }).waitFor();
    const resumed = await page.locator(".workspace").evaluate((element) => element.scrollTop);
    assert.ok(Math.abs(resumed - scroll) < 2, `resumed ${resumed}, expected ${scroll}`);
    assert.ok(position.text_anchor[0] > 100);

    // Wrapped text (not just blank lines) must also retain its actual visible row.
    await page.locator(".workspace").evaluate((element) => { element.scrollTop = 2010; });
    await page.getByRole("button", { name: "收藏", exact: true }).click();
    await page.getByRole("button", { name: "沉浸阅读", exact: true }).click();
    await page.getByRole("heading", { name: "第一章 起点" }).waitFor();
    const wrapped = await page.locator(".workspace").evaluate((element) => element.scrollTop);
    assert.ok(Math.abs(wrapped - 2010) < 2, `wrapped text resumed at ${wrapped}`);

    // No throttle wait: changing chapter must flush this final position synchronously.
    await page.locator(".workspace").evaluate((element) => { element.scrollTop = 2600; });
    await page.keyboard.press("ArrowRight");
    await page.getByRole("heading", { name: "第二章 渡口" }).waitFor();
    const prior = await page.evaluate(() => calls.filter(({ command, args }) => command === "save_local_position" && args.position.item_id === "local-chapter:0").at(-1).args.position);
    assert.ok(prior.scroll > position.scroll + 500);

    await page.getByRole("button", { name: "排版" }).click();
    await page.getByRole("slider", { name: "字号", exact: true }).fill("26");
    await page.getByRole("slider", { name: "行距", exact: true }).fill("2.1");
    await page.getByRole("slider", { name: "正文宽度", exact: true }).fill("800");
    await page.getByRole("slider", { name: "段落间距", exact: true }).fill("20");
    await page.keyboard.press("Escape");
    await page.getByRole("button", { name: "夜间模式" }).click();
    await page.waitForFunction(() => fixture.settings.night && fixture.settings.font_size === 26);
    assert.deepEqual(await page.evaluate(() => {
      const { font_size, line_height, text_width, paragraph_gap, night } = fixture.settings;
      return { font_size, line_height, text_width, paragraph_gap, night };
    }), { font_size: 26, line_height: 2.1, text_width: 800, paragraph_gap: 20, night: true });
    assert.equal(await page.evaluate(() => calls.filter(({ command }) => command === "save_reading_settings").length), 1, "slider changes should coalesce");
    await page.reload();
    await openBook(page);
    await page.getByRole("heading", { name: "第二章 渡口" }).waitFor();
    assert.equal(await page.locator("html").getAttribute("data-theme"), "night");

    await page.evaluate(() => { window.failWrites = true; });
    await page.getByRole("button", { name: "夜间模式" }).click();
    await page.evaluate(() => window.triggerClose());
    await page.getByRole("alert").waitFor();
    assert.equal(await page.evaluate(() => window.destroyed), false);
    assert.equal(await page.evaluate(() => document.body.inert), false, "failed close must restore interaction");
    assert.equal(await page.locator(".workspace").evaluate((element) => getComputedStyle(element).overflowY), "auto");
    await page.evaluate(() => { window.failWrites = false; });
    await page.getByRole("button", { name: "重试", exact: true }).click();
    await page.getByRole("alert").waitFor({ state: "hidden" });
    await page.evaluate(() => window.triggerClose());
    await page.waitForFunction(() => window.destroyed);
    assert.equal(await page.evaluate(() => fixture.settings.night), false);
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("slow close freezes reader input until its final snapshot is saved", async () => {
  const { context, page, errors } = await fixture();
  try {
    await openBook(page);
    await page.waitForFunction(() => fixture.books[0].position !== null);
    const workspace = page.locator(".workspace");
    await workspace.evaluate((element) => { element.scrollTop = 1800; });
    await page.evaluate(() => { window.pauseWrites = true; window.closeTask = window.triggerClose(); });
    await page.waitForFunction(() => blockedWrites.length > 0);
    const frozen = await page.evaluate(() => structuredClone(calls.filter(({ command }) => command === "save_local_position").at(-1).args.position));
    const before = await workspace.evaluate((element) => element.scrollTop);
    const bounds = await workspace.boundingBox();
    await page.mouse.move(bounds.x + bounds.width / 2, bounds.y + bounds.height / 2);
    await page.evaluate(() => {
      window.wheelSeen = new Promise((resolve) => document.addEventListener("wheel", () => requestAnimationFrame(() => requestAnimationFrame(resolve)), { once: true }));
    });
    await page.mouse.wheel(0, 500);
    await page.evaluate(() => wheelSeen);
    assert.equal(await workspace.evaluate((element) => element.scrollTop), before, "pending close must not accept further scrolling");
    await page.keyboard.press("ArrowRight");
    assert.equal(await page.getByRole("heading", { name: "第二章 渡口", includeHidden: true }).count(), 0, "pending close must not change chapters");
    await page.evaluate(() => releaseWrites());
    await page.evaluate(() => closeTask);
    assert.equal(await page.evaluate(() => destroyed), true);
    assert.equal(await page.evaluate(() => fixture.books[0].position.item_id), "local-chapter:0");
    assert.deepEqual(await page.evaluate(() => fixture.books[0].position), frozen, "the frozen position and UTF-8 anchor must be fully persisted");
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("a disconnected preview changes appearance without issuing any save", async () => {
  const { context, page, errors } = await fixture(false);
  try {
    await page.getByRole("button", { name: "夜间模式" }).click();
    assert.equal(await page.locator("html").getAttribute("data-theme"), "night");
    await page.evaluate(() => window.triggerClose());
    assert.equal(await page.evaluate(() => calls.some(({ command }) => command.startsWith("save_"))), false);
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("bookmarks retain actual positions, jump within/across chapters, delete and retry failed writes", async () => {
  const { context, page, errors } = await fixture();
  try {
    await openBook(page);
    const workspace = page.locator(".workspace");
    await workspace.evaluate((element) => { element.scrollTop = 2010; });
    await page.getByRole("button", { name: "书签", exact: true }).click();
    const panel = page.getByRole("dialog", { name: "书签", exact: true });
    await panel.getByText("暂无书签", { exact: true }).waitFor();
    await panel.getByRole("button", { name: "添加当前位置书签" }).click();
    await page.waitForFunction(() => fixture.books[0].bookmarks.length === 1);
    const anchor = await page.evaluate(() => structuredClone(fixture.books[0].bookmarks[0]));
    assert.ok(anchor.text_anchor[0] > 100);
    await panel.getByRole("button", { name: "添加当前位置书签" }).click();
    await panel.getByRole("button", { name: "添加当前位置书签" }).waitFor({ state: "visible" });
    await page.keyboard.press("Escape");
    assert.equal(await page.evaluate(() => fixture.books[0].bookmarks.length), 1);
    await workspace.evaluate((element) => { element.scrollTop = 3500; });
    await page.getByRole("button", { name: "书签", exact: true }).click();
    await panel.getByRole("button", { name: /跳转书签 1/ }).click();
    await page.getByRole("heading", { name: "第一章 起点" }).waitFor();
    assert.ok(Math.abs(await workspace.evaluate((element) => element.scrollTop) - 2010) < 2);

    await page.keyboard.press("ArrowRight");
    await page.getByRole("heading", { name: "第二章 渡口" }).waitFor();
    await page.getByRole("button", { name: "书签", exact: true }).click();
    await panel.getByRole("button", { name: /跳转书签 1/ }).click();
    await page.getByRole("heading", { name: "第一章 起点" }).waitFor();
    assert.ok(Math.abs(await workspace.evaluate((element) => element.scrollTop) - 2010) < 2);

    // A bookmark is a one-shot destination, not a permanent resume override.
    await workspace.evaluate((element) => { element.scrollTop = 3200; });
    await page.getByRole("button", { name: "收藏", exact: true }).click();
    await page.getByRole("button", { name: "沉浸阅读", exact: true }).click();
    await page.getByRole("heading", { name: "第一章 起点" }).waitFor();
    const newProgress = await workspace.evaluate((element) => element.scrollTop);
    assert.ok(Math.abs(newProgress - 3200) < 2, `returning to reader must resume new progress, not the last bookmark: ${newProgress}; ${JSON.stringify(await page.evaluate(() => calls.slice(-8)))}`);

    await page.reload();
    await openBook(page);
    await page.setViewportSize({ width: 520, height: 720 });
    await page.getByRole("button", { name: "书签", exact: true }).click();
    await panel.getByRole("button", { name: /跳转书签 1/ }).waitFor();
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
    await page.evaluate(() => { window.failBookmarkWrites = true; });
    await panel.getByRole("button", { name: "删除书签 1", exact: true }).click();
    await page.getByRole("alert").first().waitFor();
    assert.equal(await page.evaluate(() => fixture.books[0].bookmarks.length), 1);
    await page.keyboard.press("Escape");
    await page.evaluate(() => { window.failBookmarkWrites = false; });
    await page.getByRole("button", { name: "重试", exact: true }).click();
    await page.waitForFunction(() => fixture.books[0].bookmarks.length === 0);
    await page.getByRole("button", { name: "书签", exact: true }).click();
    await panel.getByText("暂无书签", { exact: true }).waitFor();
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("Hongguo search, pagination, detail, online reading, pinning and shelf resume handle errors and stale replies", async () => {
  const disconnected = await fixture(false);
  try {
    await disconnected.page.getByRole("button", { name: "发现", exact: true }).click();
    await disconnected.page.getByText(/书库未连接/).waitFor();
    assert.equal(await disconnected.page.getByRole("button", { name: "搜索", exact: true }).isDisabled(), true);
    assert.deepEqual(disconnected.errors, []);
  } finally { await disconnected.context.close(); }

  const { context, page, errors } = await fixture();
  try {
    await page.getByRole("button", { name: "发现", exact: true }).click();
    const input = page.getByRole("textbox", { name: "搜索红果小说" });
    await page.evaluate(() => { window.failOnlineSearch = true; });
    await input.fill("山雨");
    await input.press("Enter");
    await page.getByRole("alert").waitFor();
    await page.evaluate(() => { window.failOnlineSearch = false; window.pauseOnlineSearch = true; });
    await page.getByRole("button", { name: "重试搜索" }).click();
    await page.waitForFunction(() => onlineSearchJobs.length === 1);
    await page.evaluate(() => { window.pauseOnlineSearch = false; });
    await input.fill("无结果");
    await input.press("Enter");
    await page.getByText("没有找到匹配的小说。", { exact: true }).waitFor();
    await page.evaluate(() => onlineSearchJobs.shift()?.());
    assert.equal(await page.getByText("渡江录").count(), 0, "stale search response must not overwrite newer query");

    await input.fill("渡江");
    await input.press("Enter");
    await page.getByRole("heading", { name: "渡江录" }).waitFor();
    await page.getByRole("button", { name: "加载更多" }).click();
    await page.getByRole("heading", { name: "远岸夜航" }).waitFor();

    await page.evaluate(() => { window.failOnlineBook = true; });
    await page.getByRole("button", { name: "查看《渡江录》详情" }).click();
    await page.getByRole("alert").waitFor();
    await page.evaluate(() => { window.failOnlineBook = false; });
    await page.getByRole("button", { name: "重试详情" }).click();
    await page.getByText("第一章 雾起").waitFor();

    // Toggling night mode during the 350ms settings debounce window must not be clobbered by onShelfChanged.
    await page.getByRole("button", { name: "夜间模式", exact: true }).click();
    assert.equal(await page.evaluate(() => document.documentElement.dataset.theme), "night");
    await page.getByRole("button", { name: "加入收藏" }).click();
    await page.getByRole("button", { name: "已收藏" }).waitFor();
    assert.equal(await page.evaluate(() => document.documentElement.dataset.theme), "night", "shelf refresh must not clobber debounced theme/settings");

    await page.getByRole("button", { name: "开始阅读" }).click();
    await page.getByRole("heading", { name: "第一章 雾起" }).waitFor();
    assert.equal(await page.getByRole("button", { name: "书签", exact: true }).count(), 1);
    await page.keyboard.press("ControlOrMeta+f");
    assert.equal(await page.getByRole("button", { name: "已缓存章节", exact: true }).count(), 1);
    await page.keyboard.press("Escape");

    // Returning to Discover preserves the open detail/search context instead of wiping it.
    await page.getByRole("button", { name: "发现", exact: true }).click();
    await page.getByRole("button", { name: "返回搜索结果" }).waitFor();
    await page.getByRole("button", { name: "沉浸阅读", exact: true }).click();
    await page.getByRole("heading", { name: "第一章 雾起" }).waitFor();

    const workspace = page.locator(".workspace");
    await workspace.evaluate((element) => { element.scrollTop = 1950; });
    await page.setViewportSize({ width: 520, height: 720 });
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
    await page.getByRole("button", { name: "收藏", exact: true }).click();
    await page.getByRole("textbox", { name: "查找书架书籍" }).waitFor();
    await page.getByRole("heading", { name: "渡江录" }).waitFor();
    await page.getByRole("button", { name: /阅读《测试手记》/ }).click();
    await page.getByRole("heading", { name: "第一章 起点" }).waitFor();
    await page.getByRole("button", { name: "收藏", exact: true }).click();
    await page.getByRole("button", { name: "继续阅读《渡江录》" }).click();
    await page.getByRole("heading", { name: "第一章 雾起" }).waitFor();
    assert.ok(Math.abs(await workspace.evaluate((element) => element.scrollTop) - 1950) < 4);
    const misrouted = await page.evaluate(() => calls.filter(({ command, args }) => (command === "save_online_position" && args.bookId !== "100") || (command === "save_local_position" && args.bookId === "100")));
    assert.deepEqual(misrouted, []);
    assert.equal(await page.evaluate(() => calls.some(({ command }) => command === "save_online_position")), true);
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("online bookmarks read legacy marks, jump across chapters, isolate books and retry failed deletion", async () => {
  const { context, page, errors } = await fixture();
  try {
    await page.evaluate(() => {
      fixture.books.push({ id:"100",title:"渡江录",author:"林舟",pinned:true,origin:"hongguo",position:null,
        bookmarks:[{item_id:"11",chapter_title:"第二章 归舟",scroll:0,text_anchor:[0,0]}] });
      localStorage.setItem("fixture", JSON.stringify(fixture));
    });
    await page.reload();
    await page.getByRole("button", {name:"开始阅读《渡江录》"}).click();
    await page.getByRole("heading", {name:"第一章 雾起"}).waitFor();
    const workspace = page.locator(".workspace"), panel = page.getByRole("dialog", {name:"书签",exact:true});
    await workspace.evaluate((element) => {element.scrollTop = 2010;});
    await page.getByRole("button", {name:"书签",exact:true}).click();
    await panel.getByRole("button", {name:/跳转书签 1：第二章 归舟/}).waitFor();
    await panel.getByRole("button", {name:"添加当前位置书签"}).click();
    await panel.getByRole("button", {name:/跳转书签 2：第一章 雾起/}).waitFor();
    await panel.getByRole("button", {name:"添加当前位置书签"}).click();
    await page.waitForFunction(() => [...document.querySelectorAll(".bookmarks-panel button")].find((b) => b.textContent === "添加当前位置书签")?.disabled === false);
    assert.equal(await page.evaluate(() => fixture.books.find((b) => b.id === "100").bookmarks.length), 2);
    await panel.getByRole("button", {name:/跳转书签 1：第二章 归舟/}).click();
    await page.getByRole("heading", {name:"第二章 归舟"}).waitFor();
    await page.getByRole("button", {name:"书签",exact:true}).click();
    await panel.getByRole("button", {name:/跳转书签 2：第一章 雾起/}).click();
    await page.getByRole("heading", {name:"第一章 雾起"}).waitFor();
    assert.ok(Math.abs(await workspace.evaluate((element) => element.scrollTop) - 2010) < 3);
    await page.reload();
    await page.getByRole("button", {name:"继续阅读《渡江录》"}).click();
    await page.getByRole("heading", {name:"第一章 雾起"}).waitFor();
    await page.setViewportSize({width:520,height:720});
    await page.getByRole("button", {name:"书签",exact:true}).click();
    await panel.getByRole("button", {name:/跳转书签 2/}).waitFor();
    await page.evaluate(() => {window.failBookmarkWrites = true;});
    await panel.getByRole("button", {name:"删除书签 1",exact:true}).click();
    await page.getByRole("alert").first().waitFor();
    await page.keyboard.press("Escape");
    await page.evaluate(() => {window.failBookmarkWrites = false;});
    await page.getByRole("button", {name:"重试",exact:true}).click();
    await page.waitForFunction(() => fixture.books.find((b) => b.id === "100").bookmarks.length === 1);
    assert.equal(await page.evaluate(() => fixture.books.find((b) => b.id === "local:test").bookmarks.length), 0);
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
    assert.deepEqual(errors, []);
  } finally {await context.close();}
});

test("Hongguo cached find exposes partial coverage and validates online result jumps", async () => {
  const {context,page,errors} = await fixture();
  try {
    await page.evaluate(() => { fixture.books.push({id:"100",title:"渡江录",author:"林舟",pinned:true,origin:"hongguo",position:null}); localStorage.setItem("fixture",JSON.stringify(fixture)); });
    await page.reload();
    await page.getByRole("button",{name:"开始阅读《渡江录》"}).click();
    await page.getByRole("heading",{name:"第一章 雾起"}).waitFor();
    await page.keyboard.press("ControlOrMeta+f");
    await page.getByRole("button",{name:"已缓存章节",exact:true}).click();
    const panel=page.getByRole("region",{name:"正文查找"});
    assert.match(await panel.innerText(),/不.*下载/);
    await panel.getByRole("textbox",{name:"查找正文"}).fill("第20段");
    await panel.getByRole("button",{name:"搜索",exact:true}).click();
    await page.getByText("已搜索 1/2 章（仅本地可用正文）",{exact:true}).waitFor();
    await panel.getByRole("button",{name:/第二章 归舟 · 第20段/}).first().click();
    await page.getByRole("heading",{name:"第二章 归舟"}).waitFor();
    await page.locator("[data-find-highlight]").first().waitFor();
    assert.equal(await page.evaluate(() => calls.filter(c=>["online_search","online_browse","local_chapter"].includes(c.command)).length),0);
    await page.evaluate(() => {window.changedText=true;});
    await panel.getByRole("button",{name:/第二章 归舟 · 第20段/}).first().click();
    await page.getByRole("alert").filter({hasText:"章节正文已变化"}).waitFor();
    assert.equal(await page.locator("[data-find-highlight]").count(),0);
    await page.setViewportSize({width:520,height:720});
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth),true);
    assert.deepEqual(errors,[]);
  } finally {await context.close();}
});

test("preload toggle persists in layout settings and shelf cache clearing handles errors and retry", async () => {
  const { context, page, errors } = await fixture();
  try {
    await page.evaluate(() => {
      fixture.books.push({ id: "100", title: "渡江录", author: "林舟", pinned: true, origin: "hongguo", position: { item_id: "10", chapter_title: "第一章 雾起", scroll: 16, text_anchor: [0, 0] } });
      localStorage.setItem("fixture", JSON.stringify(fixture));
    });
    await page.reload();
    await page.getByRole("button", { name: "继续阅读《渡江录》" }).click();
    await page.getByRole("heading", { name: "第一章 雾起" }).waitFor();

    await page.getByRole("button", { name: "排版", exact: true }).click();
    const preloadCheckbox = page.getByRole("checkbox", { name: "预载下一章", exact: true });
    await preloadCheckbox.waitFor();
    assert.equal(await preloadCheckbox.isChecked(), true);
    await preloadCheckbox.uncheck();
    await page.keyboard.press("Escape");
    // Immediately turn chapter within the 350ms settings debounce window:
    // online_chapter must observe preload === false rather than stale true.
    await page.getByRole("button", { name: "下一章", exact: true }).click();
    await page.getByRole("heading", { name: "第二章 归舟" }).waitFor();
    assert.equal(await page.evaluate(() => window.lastOnlineChapterPreload), false, "chapter load must flush debounced preload setting first");

    await page.reload();
    await page.getByRole("button", { name: "继续阅读《渡江录》" }).click();
    await page.getByRole("heading", { name: "第二章 归舟" }).waitFor();
    await page.getByRole("button", { name: "排版", exact: true }).click();
    assert.equal(await page.getByRole("checkbox", { name: "预载下一章", exact: true }).isChecked(), false);
    await page.keyboard.press("Escape");

    // Preceding failed position write must block clear_online_cache until retry recovers both.
    await page.evaluate(() => { window.failWrites = true; });
    await page.locator(".workspace").evaluate((el) => { el.scrollTop = 1800; });
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "收藏", exact: true }).click();
    await page.getByRole("button", { name: "清除阅读缓存", exact: true }).click();
    await page.getByRole("alert").filter({ hasText: "fixture disk full" }).waitFor();
    assert.equal(await page.evaluate(() => window.calls.filter((c) => c.command === "clear_online_cache").length), 0);
    await page.evaluate(() => { window.failWrites = false; window.failClearCache = true; });
    await page.getByRole("button", { name: "重试清除缓存", exact: true }).click();
    await page.getByRole("alert").filter({ hasText: "fixture clear cache failed" }).waitFor();
    assert.ok(await page.evaluate(() => fixture.books.find((b) => b.id === "100").position.scroll > 1000));
    await page.evaluate(() => { window.failClearCache = false; });
    await page.getByRole("button", { name: "重试清除缓存", exact: true }).click();
    await page.getByText("在线阅读缓存已清除。", { exact: true }).waitFor();
    assert.equal(await page.getByRole("heading", { name: "渡江录", exact: true }).count(), 1);
    assert.equal(await page.getByText(/第二章 归舟/).count() > 0, true);
    await page.setViewportSize({ width: 520, height: 720 });
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("auto next chapter advances once on deliberate bottom gesture, respects setting persistence, and focus mode toggles cleanly", async () => {
  const { context, page, errors } = await fixture();
  try {
    await page.evaluate(() => { window.shortChapter = true; });
    await openBook(page);
    await page.getByRole("heading", { name: "第一章 起点" }).waitFor();
    // Initial render of a short chapter already at the bottom must not auto-advance.
    await page.waitForTimeout(80);
    assert.equal(await page.getByRole("heading", { name: "第一章 起点" }).count(), 1);

    const workspace = page.locator(".workspace");
    const box = await workspace.boundingBox();
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    // Tiny trackpad tail noise must not trigger auto-next.
    await page.mouse.wheel(0, 2);
    await page.waitForTimeout(60);
    assert.equal(await page.getByRole("heading", { name: "第一章 起点" }).count(), 1);

    // Deliberate downward wheel at bottom advances to chapter 2 once.
    await page.mouse.wheel(0, 120);
    await page.getByRole("heading", { name: "第二章 渡口" }).waitFor();
    await page.waitForFunction(() => fixture.read_chapters?.["local:test"]?.includes("local-chapter:0"));
    // Last chapter has no next chapter; scrolling further must stay on chapter 2 without errors.
    await page.mouse.wheel(0, 120);
    await page.waitForTimeout(60);
    assert.equal(await page.getByRole("heading", { name: "第二章 渡口" }).count(), 1);

    // Return to chapter 1 and verify turning off auto_next_chapter persists and stops wheel/End triggers.
    await page.getByRole("button", { name: "上一章", exact: true }).click();
    await page.getByRole("heading", { name: "第一章 起点" }).waitFor();
    await page.getByRole("button", { name: "排版", exact: true }).click();
    const autoCheckbox = page.getByRole("checkbox", { name: "触底自动下一章", exact: true });
    await autoCheckbox.waitFor();
    assert.equal(await autoCheckbox.isChecked(), true);
    await autoCheckbox.uncheck();
    await page.keyboard.press("Escape");
    await page.getByRole("slider", { name: "字号", exact: true }).waitFor({ state: "hidden" });
    await page.mouse.wheel(0, 120);
    await page.keyboard.press("End");
    await page.waitForTimeout(80);
    assert.equal(await page.getByRole("heading", { name: "第一章 起点" }).count(), 1, "disabled auto_next_chapter must not advance");
    await page.waitForFunction(() => window.fixture.settings.auto_next_chapter === false);

    await page.reload();
    await page.evaluate(() => { window.shortChapter = false; });
    await openBook(page);
    await page.getByRole("button", { name: "排版", exact: true }).click();
    assert.equal(await page.getByRole("checkbox", { name: "触底自动下一章", exact: true }).isChecked(), false);
    await page.getByRole("checkbox", { name: "触底自动下一章", exact: true }).check();
    await page.keyboard.press("Escape");
    await page.getByRole("slider", { name: "字号", exact: true }).waitFor({ state: "hidden" });
    await page.waitForFunction(() => window.fixture.settings.auto_next_chapter === true);

    // Long chapter: scroll near bottom and press PageDown to advance.
    await page.getByRole("heading", { name: "第一章 起点" }).focus();
    await workspace.evaluate((el) => { el.scrollTop = el.scrollHeight - el.clientHeight; });
    await page.keyboard.press("PageDown");
    await page.getByRole("heading", { name: "第二章 渡口" }).waitFor();
    await page.waitForFunction(() => fixture.read_chapters?.["local:test"]?.includes("local-chapter:0"));

    // Focus mode: button and F11 hide top/bottom chrome while keeping layout popover & layered Escape.
    await page.getByRole("button", { name: "专注阅读", exact: true }).click();
    assert.equal(await page.getByRole("navigation", { name: "主导航" }).count(), 0);
    assert.equal(await page.locator("footer.status").count(), 0);
    await page.getByRole("button", { name: "排版", exact: true }).click();
    await page.getByRole("slider", { name: "字号", exact: true }).waitFor();
    await page.keyboard.press("Escape");
    await page.getByRole("slider", { name: "字号", exact: true }).waitFor({ state: "hidden" });
    assert.equal(await page.getByRole("navigation", { name: "主导航" }).count(), 0, "closing layout popover with Escape must keep focus mode active");

    await page.keyboard.press("ControlOrMeta+f");
    await page.getByRole("textbox", { name: "查找正文" }).waitFor();
    await page.keyboard.press("Escape");
    await page.getByRole("textbox", { name: "查找正文" }).waitFor({ state: "hidden" });
    assert.equal(await page.getByRole("navigation", { name: "主导航" }).count(), 0, "closing find bar with Escape must keep focus mode active");

    // Plain Escape exits focus mode and restores chrome.
    await page.keyboard.press("Escape");
    await page.getByRole("navigation", { name: "主导航" }).waitFor();
    assert.equal(await page.locator("footer.status").count(), 1);

    // F11 toggles focus mode on and off.
    await page.keyboard.press("F11");
    assert.equal(await page.getByRole("navigation", { name: "主导航" }).count(), 0);
    await page.getByRole("button", { name: "退出专注", exact: true }).click();
    await page.getByRole("navigation", { name: "主导航" }).waitFor();

    await page.setViewportSize({ width: 520, height: 720 });
    await page.keyboard.press("F11");
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("focus mode handles open dialogs, pointer click on find close, night toggle, 480px toolbar, and inertial wheel stream", async () => {
  const { context, page, errors } = await fixture();
  try {
    await page.evaluate(() => { window.shortChapter = true; window.threeChapters = true; });
    await openBook(page);
    await page.getByRole("heading", { name: "第一章 起点" }).waitFor();

    // 1. Non-focused narrow reader at 480px must not overflow horizontally.
    await page.setViewportSize({ width: 480, height: 720 });
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true, "480px normal reader toolbar must not overflow");
    await page.setViewportSize({ width: 1000, height: 720 });

    // 2. Pressing F11 while Catalog Dialog is open must not wedge Escape or keyboard shortcuts.
    await page.getByRole("button", { name: "目录", exact: true }).click();
    await page.getByRole("dialog", { name: "目录", exact: true }).waitFor();
    await page.keyboard.press("F11");
    assert.equal(await page.getByRole("navigation", { name: "主导航" }).count(), 0);
    await page.keyboard.press("Escape");
    await page.getByRole("navigation", { name: "主导航" }).waitFor();
    assert.equal(await page.getByRole("dialog", { name: "目录", exact: true }).count(), 0);

    // 3. Focus mode find bar right-side close button must be clickable (not covered by .focus-controls) and night mode must be available in layout popover.
    await page.keyboard.press("F11");
    await page.keyboard.press("ControlOrMeta+f");
    await page.getByRole("textbox", { name: "查找正文" }).waitFor();
    await page.getByRole("button", { name: "关闭查找", exact: true }).click();
    await page.getByRole("textbox", { name: "查找正文" }).waitFor({ state: "hidden" });
    assert.equal(await page.getByRole("navigation", { name: "主导航" }).count(), 0, "clicking 关闭查找 must not hit 退出专注");

    await page.getByRole("button", { name: "排版", exact: true }).click();
    await page.getByRole("checkbox", { name: "夜间模式", exact: true }).check();
    assert.equal(await page.locator("html").getAttribute("data-theme"), "night");
    await page.keyboard.press("Escape");
    await page.keyboard.press("Escape");
    await page.getByRole("navigation", { name: "主导航" }).waitFor();

    // 4. Ongoing trackpad inertia stream immediately after advancing Chapter 1 must not cascade straight to Chapter 3.
    await page.waitForTimeout(200);
    const workspace = page.locator(".workspace");
    const box = await workspace.boundingBox();
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.wheel(0, 100);
    await page.getByRole("heading", { name: "第二章 渡口" }).waitFor();
    // Immediate trailing inertial wheel event (<50ms after Chapter 2 mount) must be ignored.
    await page.mouse.wheel(0, 60);
    await page.waitForTimeout(60);
    assert.equal(await page.getByRole("heading", { name: "第二章 渡口" }).count(), 1, "trailing inertial wheel must not skip Chapter 2");
    // After a brief quiet gap, a fresh wheel gesture advances to Chapter 3, including DOM_DELTA_LINE mode.
    await page.waitForTimeout(200);
    await workspace.evaluate((el) => {
      el.dispatchEvent(new WheelEvent("wheel", { deltaY: 3, deltaMode: WheelEvent.DOM_DELTA_LINE, bubbles: true }));
    });
    await page.getByRole("heading", { name: "第三章 远行" }).waitFor();
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("shelf sort, groups, pin/remove confirmations, local import, source config, and backup/restore work end-to-end", async () => {
  const { context, page, errors } = await fixture();
  try {
    await page.evaluate(() => {
      fixture.books.push(
        { id: "100", title: "阿房志", author: "张生", pinned: true, position: null, origin: "hongguo" },
        { id: "200", title: "云海录", author: "白石", pinned: false, position: { item_id: "10", chapter_title: "第一章", scroll: 0, text_anchor: null }, origin: "hongguo" }
      );
      localStorage.setItem("fixture", JSON.stringify(fixture));
    });
    await page.reload();
    await page.getByRole("heading", { name: "测试手记" }).waitFor();

    // 1. Shelf sort (title = 1, author = 2) persists across reload
    await page.getByRole("combobox", { name: "书架排序" }).selectOption("1");
    await page.waitForFunction(() => fixture.settings.shelf_sort === 1);
    assert.deepEqual(await page.locator(".shelf-books h2").allTextContents(), ["测试手记", "阿房志"]);
    await page.getByRole("combobox", { name: "书架排序" }).selectOption("2");
    await page.waitForFunction(() => fixture.settings.shelf_sort === 2);
    assert.deepEqual(await page.locator(".shelf-books h2").allTextContents(), ["阿房志", "测试手记"]);
    await page.reload();
    assert.equal(await page.getByRole("combobox", { name: "书架排序" }).inputValue(), "2");
    assert.deepEqual(await page.locator(".shelf-books h2").allTextContents(), ["阿房志", "测试手记"]);

    // 2. Group creation, move, filter, rename, delete + 520px narrow check with 38-char group name
    const longGroup = "这是一个超长自定义书架分组名称用于窄窗五百二十像素无横向溢出验证测试三十八字";
    await page.getByRole("button", { name: "管理分组", exact: true }).click();
    await page.getByRole("textbox", { name: "分组名称" }).fill(longGroup);
    await page.getByRole("button", { name: "新建分组", exact: true }).click();
    assert.equal(await page.getByRole("combobox", { name: "书架分组" }).inputValue(), `group:${longGroup}`);
    assert.equal(await page.locator(".shelf-books li").count(), 0);
    await page.getByRole("combobox", { name: "书架分组" }).selectOption("all");
    await page.getByRole("combobox", { name: "《测试手记》分组" }).selectOption(longGroup);
    await page.setViewportSize({ width: 520, height: 720 });
    assert.equal(await page.locator(".workspace").evaluate((el) => el.scrollWidth <= el.clientWidth), true, "long group select must not overflow workspace at 520px");
    await page.setViewportSize({ width: 1000, height: 720 });
    await page.getByRole("combobox", { name: "书架分组" }).selectOption(`group:${longGroup}`);
    assert.equal(await page.locator(".shelf-books h2").count(), 1);
    await page.getByRole("button", { name: "管理分组", exact: true }).click();
    await page.getByRole("textbox", { name: "分组名称" }).fill("年度书单");
    await page.getByRole("button", { name: "重命名当前分组", exact: true }).click();
    assert.equal(await page.getByRole("combobox", { name: "书架分组" }).inputValue(), "group:年度书单");
    await page.getByRole("button", { name: "管理分组", exact: true }).click();
    await page.getByRole("button", { name: "删除当前分组…", exact: true }).click();
    await page.getByRole("button", { name: "确认删除分组", exact: true }).click();
    assert.equal(await page.getByRole("combobox", { name: "书架分组" }).inputValue(), "all");

    // 3. Per-card pin toggle + rollback on write failure + footer Retry syncs UI, and Source name reflected on shelf and Discover eyebrow
    await page.evaluate(() => { window.failWrites = true; });
    await page.getByRole("checkbox", { name: "收藏《阿房志》到书架" }).click();
    await page.getByRole("alert").filter({ hasText: "保存失败" }).waitFor();
    assert.equal(await page.getByRole("heading", { name: "阿房志" }).count(), 1, "failed unpin must roll back optimistic shelf state");
    assert.equal(await page.getByRole("checkbox", { name: "收藏《阿房志》到书架" }).isChecked(), true);
    // Clicking footer 重试 must re-apply the unpinned state to React UI as well as disk!
    await page.evaluate(() => { window.failWrites = false; });
    await page.getByRole("button", { name: "重试", exact: true }).click();
    await page.waitForFunction(() => fixture.books.find((b) => b.id === "100").pinned === false);
    assert.equal(await page.getByRole("heading", { name: "阿房志" }).count(), 0, "footer Retry must sync React shelf state with retried unpin");
    // Now also verify modal beforeWrite uses saves.retry() when another failed write is pending!
    await page.getByRole("button", { name: "全部记录", exact: true }).click();
    await page.evaluate(() => { window.failWrites = true; });
    await page.getByRole("checkbox", { name: "收藏《阿房志》到书架" }).click();
    await page.getByRole("alert").filter({ hasText: "保存失败" }).waitFor();
    await page.evaluate(() => { window.failWrites = false; });
    await page.getByRole("button", { name: "书源管理…", exact: true }).click();
    const srcDialog = page.getByRole("dialog", { name: "书源管理", exact: true });
    await srcDialog.getByRole("textbox", { name: "书源配置链接" }).fill("https://example.com/source.json");
    await srcDialog.getByRole("button", { name: "读取配置", exact: true }).click();
    assert.equal(await srcDialog.getByRole("textbox", { name: "书源显示名" }).inputValue(), "红果精简源");
    await srcDialog.getByRole("textbox", { name: "书源显示名" }).fill("自定红果");
    await srcDialog.getByRole("button", { name: "保存名称", exact: true }).click();
    await srcDialog.waitFor({ state: "hidden" });
    assert.equal(await page.evaluate(() => fixture.books.find((b) => b.id === "100").pinned), true, "beforeWrite saves.retry() flushed the queued pin task");
    await page.getByRole("button", { name: "收藏", exact: true }).first().click();
    await page.getByText(/自定红果 · 张生/).waitFor();
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "发现", exact: true }).click();
    await page.getByText("自定红果书源", { exact: true }).waitFor();
    // Open Discover detail for book 100 so we can verify detailPinned updates when removed later
    await page.getByRole("textbox", { name: "搜索红果小说" }).fill("渡江");
    await page.getByRole("button", { name: "搜索", exact: true }).click();
    await page.getByRole("button", { name: "查看《渡江录》详情", exact: true }).click();
    await page.getByRole("button", { name: "已收藏", exact: true }).waitFor();
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "收藏", exact: true }).click();

    // 4. Backup export at Chapter 1, then advance active reader to Chapter 2 + night mode
    await page.getByRole("button", { name: /阅读《测试手记》/ }).click();
    await page.getByRole("heading", { name: "第一章 起点" }).waitFor();
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "收藏", exact: true }).click();
    await page.getByRole("button", { name: "备份与恢复…", exact: true }).click();
    const backupDialog = page.getByRole("dialog", { name: "备份与恢复", exact: true });
    assert.equal(await backupDialog.getByRole("textbox", { name: "备份文件路径" }).inputValue(), "/tmp/qidu-backup.json");
    await backupDialog.getByRole("button", { name: "导出备份", exact: true }).click();
    await backupDialog.getByText("备份已导出", { exact: true }).waitFor();
    await backupDialog.getByRole("button", { name: "关闭", exact: true }).click();

    // Mutate theme & advance Testing Book to Chapter 2 AFTER backup was exported
    await page.getByRole("button", { name: "夜间模式", exact: true }).click();
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "沉浸阅读", exact: true }).click();
    await page.keyboard.press("ArrowRight");
    await page.getByRole("heading", { name: "第二章 渡口" }).waitFor();
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "收藏", exact: true }).click();

    // 5. Clear unpinned, remove book 100 (verifying Discover detail reflects unpinned), and remove Testing Book
    await page.getByRole("button", { name: "阅读历史", exact: true }).click();
    await page.getByRole("heading", { name: "云海录" }).waitFor();
    await page.getByRole("button", { name: "清理未收藏记录…", exact: true }).click();
    await page.getByRole("dialog", { name: "清理未收藏记录？", exact: true }).getByRole("button", { name: "确认移除", exact: true }).click();
    assert.equal(await page.getByRole("heading", { name: "云海录" }).count(), 0);

    await page.getByRole("button", { name: "全部记录", exact: true }).click();
    await page.getByRole("button", { name: "移除《阿房志》…", exact: true }).click();
    await page.getByRole("dialog", { name: "从书架移除？", exact: true }).getByRole("button", { name: "确认移除", exact: true }).click();
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "发现", exact: true }).click();
    await page.getByRole("button", { name: "加入收藏", exact: true }).waitFor();
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "收藏", exact: true }).click();

    await page.getByRole("button", { name: "移除《测试手记》…", exact: true }).click();
    await page.getByRole("dialog", { name: "从书架移除？", exact: true }).getByRole("button", { name: "取消", exact: true }).click();
    assert.equal(await page.getByRole("heading", { name: "测试手记" }).count(), 1);
    await page.getByRole("button", { name: "移除《测试手记》…", exact: true }).click();
    await page.getByRole("dialog", { name: "从书架移除？", exact: true }).getByRole("button", { name: "确认移除", exact: true }).click();
    assert.equal(await page.getByRole("heading", { name: "测试手记" }).count(), 0);
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "沉浸阅读", exact: true }).click();
    await page.getByRole("heading", { name: "江南来的雨" }).waitFor();
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "收藏", exact: true }).click();

    // 6. Local import dialog: cancelling mid-prepare ignores late preview; retry after failed save opens reader
    await page.evaluate(() => { window.pausePrepareImport = true; });
    await page.getByRole("button", { name: "导入书籍…", exact: true }).click();
    const importDialog = page.getByRole("dialog", { name: "导入书籍", exact: true });
    await importDialog.getByRole("textbox", { name: "HTTP(S) 下载链接" }).fill("https://example.com/slow.epub");
    await importDialog.getByRole("button", { name: "读取链接", exact: true }).click();
    await importDialog.getByRole("button", { name: "关闭", exact: true }).click();
    await page.evaluate(() => { window.pausePrepareImport = false; window.prepareImportJobs.splice(0).forEach((fn) => fn()); });
    await page.getByRole("button", { name: "导入书籍…", exact: true }).click();
    assert.equal(await importDialog.getByRole("textbox", { name: "书名" }).count(), 0, "cancelled in-flight prepare must not leak preview on reopen");
    await importDialog.getByRole("textbox", { name: "HTTP(S) 下载链接" }).fill("https://example.com/book.epub");
    await importDialog.getByRole("button", { name: "读取链接", exact: true }).click();
    assert.equal(await importDialog.getByRole("textbox", { name: "书名" }).inputValue(), "远岸新书");
    await importDialog.getByRole("textbox", { name: "书名" }).fill("重命名导入书");
    await page.evaluate(() => { window.failImportCommit = true; });
    await importDialog.getByRole("button", { name: "确认导入", exact: true }).click();
    await importDialog.getByRole("alert").filter({ hasText: "书架保存失败" }).waitFor();
    await page.evaluate(() => { window.failImportCommit = false; });
    await importDialog.getByRole("button", { name: "确认导入", exact: true }).click();
    await page.getByRole("heading", { name: "第一章 起点" }).waitFor();
    await page.getByText(/重命名导入书/).waitFor();
    await page.keyboard.press("ArrowRight");
    await page.getByRole("heading", { name: "第二章 渡口" }).waitFor();

    // 7. Restore backup restores theme (paper), books, AND clears active reader state so Chapter 2 cannot overwrite restored Chapter 1!
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "收藏", exact: true }).click();
    await page.getByRole("button", { name: "备份与恢复…", exact: true }).click();
    await page.setViewportSize({ width: 520, height: 720 });
    assert.equal(await page.locator(".workspace").evaluate((el) => el.scrollWidth <= el.clientWidth), true);
    await backupDialog.getByRole("button", { name: "从此文件恢复…", exact: true }).click();
    await backupDialog.getByRole("button", { name: "确认恢复", exact: true }).click();
    await backupDialog.getByText("备份已恢复", { exact: true }).waitFor();
    await backupDialog.getByRole("button", { name: "关闭", exact: true }).click();
    assert.equal(await page.locator("html").getAttribute("data-theme"), "paper", "restore must re-apply backed-up settings");
    assert.equal(await page.getByText("已导入《重命名导入书》").count(), 0, "shelfNotice must clear on restore");
    await page.getByRole("heading", { name: "测试手记" }).waitFor();
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "沉浸阅读", exact: true }).click();
    await page.getByRole("heading", { name: "江南来的雨" }).waitFor();
    assert.equal(await page.evaluate(() => fixture.books.find((b) => b.id === "local:test").position.item_id), "local-chapter:0", "stale reader state must not overwrite restored chapter 1");
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("read-aloud starts from current paragraph or selection, highlights and follows spoken chunks without triggering auto-next, persists voice/follow, handles timers/errors, and stops on chapter/scene/close", async () => {
  const { page, context, errors } = await fixture();
  try {
    await openBook(page);
    await page.getByRole("heading", { name: "第一章 起点" }).waitFor();

    // 1. Scroll down to paragraph ~15 and click 听书 -> starts from current visible paragraph!
    await page.locator(".workspace").evaluate((el) => { el.scrollTop = 1600; el.dispatchEvent(new Event("scroll")); });
    await page.getByRole("button", { name: "听书", exact: true }).click();
    await page.getByText("正在朗读", { exact: true }).waitFor();
    const firstStart = await page.evaluate(() => calls.findLast((c) => c.command === "read_aloud_start")?.args?.request);
    assert.ok(firstStart && firstStart.anchor > 800, `expected anchor > 800 from scroll position, got ${JSON.stringify(firstStart)}`);
    assert.ok(await page.locator("[data-spoken-highlight]").count() >= 1, "active spoken chunk must render non-invasive highlight");

    // 2. Follow-along scrolling moves viewport to offscreen chunk AND reaching bottom does NOT trigger auto-next chapter!
    const lastParagraphRange = await page.evaluate(() => {
      const body = document.querySelector(".chapter-text");
      const paragraphs = [...body.children];
      const encoder = new TextEncoder();
      let offset = 0;
      for (let i = 0; i < paragraphs.length - 1; i++) offset += encoder.encode(paragraphs[i].textContent).length + 1;
      const lastLen = encoder.encode(paragraphs.at(-1).textContent).length;
      window.readAloudState = {
        ...window.readAloudState,
        active_range: { start: offset, end: offset + lastLen },
      };
      return { offset, lastLen };
    });
    assert.ok(lastParagraphRange.lastLen > 0);
    await page.waitForFunction(() => {
      const ws = document.querySelector(".workspace");
      return ws && ws.scrollTop + ws.clientHeight >= ws.scrollHeight - 200;
    });
    // Even if user scrolls slightly at bottom while follow-along is playing, auto-next must stay suppressed!
    await page.mouse.move(400, 360);
    await page.mouse.wheel(0, 120);
    await page.waitForTimeout(160);
    assert.equal(await page.getByRole("heading", { name: "第一章 起点" }).count(), 1, "follow-along playback at bottom must not trigger auto-next chapter");

    // 3. Unchecking 跟读滚动 stops pulling viewport back even when active_range advances to a new offscreen chunk, and persists read_aloud_follow + voice
    const prevHighlightTop = await page.locator("[data-spoken-highlight]").first().evaluate((el) => el.style.top);
    await page.getByRole("checkbox", { name: "跟读滚动" }).click();
    await page.locator(".workspace").evaluate((el) => { el.scrollTop = 100; el.dispatchEvent(new Event("scroll")); });
    await page.evaluate(() => {
      const body = document.querySelector(".chapter-text");
      const paragraphs = [...body.children];
      const encoder = new TextEncoder();
      const targetIdx = paragraphs.length - 5;
      let offset = 0;
      for (let i = 0; i < targetIdx; i++) offset += encoder.encode(paragraphs[i].textContent).length + 1;
      const len = encoder.encode(paragraphs[targetIdx].textContent).length;
      window.readAloudState = { ...window.readAloudState, active_range: { start: offset, end: offset + len } };
    });
    await page.waitForFunction((oldTop) => {
      const el = document.querySelector("[data-spoken-highlight]");
      return el && el.style.top !== oldTop;
    }, prevHighlightTop);
    assert.ok((await page.locator(".workspace").evaluate((el) => el.scrollTop)) < 300, "with follow unchecked, advancing active_range to offscreen paragraph must not pull scrollTop");

    await page.getByRole("combobox", { name: "朗读声音" }).selectOption("yunxi");
    assert.equal(await page.evaluate(() => window.lastReadAloudVoice), "yunxi", "voice change must notify backend immediately");
    await page.waitForFunction(() => fixture.settings.read_aloud_voice === "yunxi" && fixture.settings.read_aloud_follow === false);

    // 4. Pause/Resume + SleepTimer (15m countdown & chapter_end)
    await page.getByRole("button", { name: "暂停", exact: true }).click();
    await page.getByText("朗读已暂停", { exact: true }).waitFor();
    await page.getByRole("combobox", { name: "定时停止" }).selectOption("minutes15");
    await page.getByText("定时 15:00", { exact: true }).waitFor();
    await page.getByRole("combobox", { name: "定时停止" }).selectOption("chapter_end");
    await page.getByText("定时：本章结束", { exact: true }).waitFor();
    await page.getByRole("button", { name: "继续", exact: true }).click();
    await page.getByText("正在朗读", { exact: true }).waitFor();

    // 5. Focus Mode + narrow windows (480px, 520px, AND 530px breakpoint region) keep controls accessible without horizontal overflow!
    for (const width of [480, 520, 530]) {
      await page.setViewportSize({ width, height: 720 });
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `toolbar/aloud overflowed at ${width}px`);
    }
    await page.keyboard.press("F11");
    await page.getByRole("button", { name: "退出专注" }).waitFor();
    await page.getByText("正在朗读", { exact: true }).waitFor();
    for (const width of [480, 530]) {
      await page.setViewportSize({ width, height: 720 });
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `focus mode overflowed at ${width}px`);
    }
    await page.keyboard.press("Escape");
    await page.getByRole("navigation", { name: "主导航" }).waitFor();
    await page.getByText("正在朗读", { exact: true }).waitFor();

    // 6. Stop + Pending start race + Text selection start (mid-paragraph emoji & trailing endContainer) + Error clearing on chapter nav
    await page.getByRole("button", { name: "停止", exact: true }).click();
    assert.equal(await page.locator("[data-spoken-highlight]").count(), 0);

    // Pending start: 暂停 and 定时停止 must be disabled while starting, and clicking 停止 before start resolves must keep backend & UI idle!
    await page.evaluate(() => { window.pauseReadAloudStart = true; });
    await page.getByRole("button", { name: "开始朗读", exact: true }).click();
    await page.waitForFunction(() => window.readAloudStartJobs.length === 1);
    assert.equal(await page.getByRole("button", { name: "暂停", exact: true }).isDisabled(), true, "暂停 must be disabled while start IPC is pending");
    assert.equal(await page.getByRole("combobox", { name: "定时停止" }).isDisabled(), true, "定时停止 must be disabled while start IPC is pending");
    await page.getByRole("button", { name: "停止", exact: true }).click();
    await page.evaluate(() => { window.pauseReadAloudStart = false; window.readAloudStartJobs.splice(0).forEach((fn) => fn()); });
    await page.waitForTimeout(80);
    assert.equal(await page.evaluate(() => window.readAloudState.status), "idle", "stopped pending start must remain idle on late resolve");
    await page.getByRole("button", { name: "开始朗读", exact: true }).waitFor();

    // Superseded pending start (#1) resolving after a newer start (#2) is active must NOT call stopReadAloud() on #2!
    await page.evaluate(() => { window.pauseReadAloudStart = true; });
    await page.getByRole("button", { name: "开始朗读", exact: true }).click();
    await page.waitForFunction(() => window.readAloudStartJobs.length === 1);
    await page.getByRole("button", { name: "停止", exact: true }).click();
    await page.evaluate(() => { window.pauseReadAloudStart = false; });
    await page.getByRole("button", { name: "开始朗读", exact: true }).click();
    await page.getByRole("button", { name: "暂停", exact: true }).waitFor();
    await page.evaluate(() => { window.readAloudStartJobs.splice(0).forEach((fn) => fn()); });
    await page.waitForTimeout(80);
    assert.equal(await page.evaluate(() => window.readAloudState.status), "playing", "late superseded start (#1) must not stop active newer start (#2)");
    await page.getByRole("button", { name: "停止", exact: true }).click();

    // Select mid-paragraph TEXT_NODE after emoji in paragraph 4 and extending onto .chapter-controls
    const expectedMidOffset = await page.evaluate(() => {
      const ps = [...document.querySelectorAll(".chapter-text p")];
      const p4 = ps[4];
      const textNode = p4.firstChild;
      const idx = p4.textContent.indexOf("乙"); // right after "第4段 甲😀"
      const range = document.createRange();
      range.setStart(textNode, idx);
      range.setEnd(document.querySelector(".chapter-controls"), 0);
      const sel = window.getSelection();
      sel.removeAllRanges();
      sel.addRange(range);
      const enc = new TextEncoder();
      const prefix = ps.slice(0, 4).reduce((sum, p) => sum + enc.encode(p.textContent).length + 1, 0);
      return prefix + enc.encode(p4.textContent.slice(0, idx)).length;
    });
    await page.getByRole("button", { name: "开始朗读", exact: true }).click();
    const selStart = await page.evaluate(() => calls.findLast((c) => c.command === "read_aloud_start")?.args?.request?.anchor);
    assert.equal(selStart, expectedMidOffset, "mid-paragraph emoji selection extending past body must compute exact UTF-8 anchor");
    await page.evaluate(() => window.getSelection()?.removeAllRanges());

    // Chapter switch stops playback automatically
    await page.keyboard.press("ArrowRight");
    await page.getByRole("heading", { name: "第二章 渡口" }).waitFor();
    await page.waitForFunction(() => window.readAloudState.status === "idle");

    // Provider error surfaces alert in read-aloud bar AND clears when navigating to another chapter
    await page.evaluate(() => { window.failReadAloud = "找不到朗读组件，请重新打开完整的栖读应用。"; });
    await page.getByRole("button", { name: "开始朗读", exact: true }).click();
    await page.getByRole("alert").filter({ hasText: "找不到朗读组件" }).waitFor();
    await page.keyboard.press("ArrowLeft");
    await page.getByRole("heading", { name: "第一章 起点" }).waitFor();
    assert.equal(await page.getByRole("alert").filter({ hasText: "找不到朗读组件" }).count(), 0, "chapter switch must clear stale idle read-aloud error");
    await page.keyboard.press("ArrowRight");
    await page.getByRole("heading", { name: "第二章 渡口" }).waitFor();

    // Scene switch & window close stop active playback
    await page.evaluate(() => { window.failReadAloud = ""; });
    await page.getByRole("button", { name: "开始朗读", exact: true }).click();
    await page.getByText("正在朗读", { exact: true }).waitFor();
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "收藏", exact: true }).click();
    await page.waitForFunction(() => window.readAloudState.status === "idle");

    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "沉浸阅读", exact: true }).click();
    await page.getByRole("heading", { name: "第二章 渡口" }).waitFor();
    await page.getByRole("button", { name: "听书", exact: true }).click();
    await page.getByText("正在朗读", { exact: true }).waitFor();
    await page.evaluate(() => window.triggerClose());
    await page.waitForFunction(() => window.destroyed === true);
    assert.equal(await page.evaluate(() => window.readAloudState.status), "idle");
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("read-aloud speed is remembered and changes the active playback rate", async () => {
  const { page, context, errors } = await fixture();
  try {
    await openBook(page);
    await page.getByRole("button", { name: "听书", exact: true }).click();
    await page.getByText("正在朗读", { exact: true }).waitFor();
    const speed = page.getByRole("combobox", { name: "朗读速度" });
    await speed.selectOption("1.5");
    await page.waitForFunction(() => window.fixture.settings.read_aloud_speed === 1.5);
    assert.equal(
      await page.evaluate(() => calls.findLast((call) => call.command === "read_aloud_set_speed")?.args.speed),
      1.5
    );
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("automatic scrolling timers keep counting while paused and stop without advancing the chapter", async () => {
  const { page, context, errors } = await fixture();
  try {
    await page.clock.install();
    await openBook(page);
    await page.getByRole("combobox", { name: "自动滚动定时" }).selectOption("minutes15");
    await page.getByRole("button", { name: "自动滚动", exact: true }).click();
    await page.getByRole("button", { name: "暂停自动滚动", exact: true }).click();
    await page.clock.fastForward(15 * 60 * 1000);
    await page.getByRole("button", { name: "自动滚动", exact: true }).waitFor();
    assert.equal(await page.getByRole("heading", { name: "第一章 起点", exact: true }).count(), 1);
    await page.getByRole("combobox", { name: "自动滚动定时" }).selectOption("chapter_end");
    await page.getByRole("button", { name: "自动滚动", exact: true }).click();
    await page.locator(".workspace").evaluate((element) => { element.scrollTop = element.scrollHeight - element.clientHeight; });
    await page.clock.fastForward(1000);
    await page.getByRole("button", { name: "自动滚动", exact: true }).waitFor();
    assert.equal(await page.getByRole("heading", { name: "第一章 起点", exact: true }).count(), 1, "chapter-end timer stops before automatic advancement");
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("prevent-sleep preference only holds an assertion during active auto-scroll or playback", async () => {
  const { page, context, errors } = await fixture();
  try {
    await openBook(page);
    await page.getByRole("button", { name: "排版", exact: true }).click();
    const setting = page.getByRole("checkbox", { name: "防止系统休眠" });
    assert.equal(await setting.isChecked(), false);
    await setting.check();
    await page.keyboard.press("Escape");
    await page.getByRole("button", { name: "自动滚动", exact: true }).click();
    await page.waitForFunction(() => window.powerActive);
    await page.getByRole("button", { name: "暂停自动滚动", exact: true }).click();
    await page.waitForFunction(() => !window.powerActive);
    await page.getByRole("button", { name: "听书", exact: true }).click();
    await page.getByText("正在朗读", { exact: true }).waitFor();
    await page.waitForFunction(() => window.powerActive);
    await page.getByRole("button", { name: "停止", exact: true }).click();
    await page.waitForFunction(() => !window.powerActive);
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("catalog jumps save exact prior positions and return without restarting reading modes", async () => {
  const { page, context, errors } = await fixture();
  try {
    await openBook(page);
    const workspace = page.locator(".workspace");
    await workspace.evaluate((element) => { element.scrollTop = 1700; element.dispatchEvent(new Event("scroll")); });
    const priorTop = await workspace.evaluate((element) => element.scrollTop);
    await page.getByRole("button", { name: "目录", exact: true }).click();
    await page.getByRole("dialog", { name: "目录" }).getByRole("button", { name: "第二章 渡口", exact: true }).click();
    await page.getByRole("heading", { name: "第二章 渡口", exact: true }).waitFor();
    await page.getByRole("button", { name: "阅读位置历史" }).click();
    await page.getByRole("button", { name: "《测试手记》 · 第一章 起点" }).click();
    await page.getByRole("heading", { name: "第一章 起点", exact: true }).waitFor();
    assert.ok(Math.abs(await workspace.evaluate((element) => element.scrollTop) - priorTop) < 40);
    assert.equal(await page.evaluate(() => calls.filter((call) => call.command === "read_aloud_start").length), 0);
    assert.equal(await page.getByRole("button", { name: "自动滚动", exact: true }).count(), 1);
    await page.getByRole("button", { name: "阅读位置历史" }).click();
    await page.evaluate(() => { window.failWrites = true; });
    await page.getByRole("button", { name: "《测试手记》 · 第一章 起点" }).click();
    await page.getByText(/无法返回到该阅读位置/).waitFor();
    await page.getByText(/保存当前位置失败/).waitFor();
    assert.equal(await page.getByText(/可能已删除/).count(), 0, "a save failure must not be reported as a stale/deleted history entry");
    await page.evaluate(() => { window.failWrites = false; });
    await page.locator("footer.status").getByRole("button", { name: "重试", exact: true }).click();
    await page.locator("footer.status .save-error").waitFor({ state: "hidden" });
    await page.locator(".empty-scene").getByRole("button", { name: "重试", exact: true }).click();
    await page.getByRole("heading", { name: "第一章 起点", exact: true }).waitFor();
    assert.equal(await page.getByText(/无法返回到该阅读位置/).count(), 0);
    await page.getByRole("button", { name: "阅读位置历史" }).click();
    await page.evaluate(() => { window.fixture.books = []; localStorage.setItem("fixture", JSON.stringify(window.fixture)); });
    await page.getByRole("button", { name: "《测试手记》 · 第一章 起点" }).click();
    await page.getByText(/书籍或章节可能已删除/).waitFor();
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("download task center is reachable from shelf and reader and retries the active backend job", async () => {
  const { page, context, errors } = await fixture();
  try {
    await page.getByRole("button", { name: "下载任务中心", exact: true }).click();
    await page.getByRole("dialog", { name: "下载任务中心" }).getByText("当前没有下载或导出任务。").waitFor();
    await page.keyboard.press("Escape");
    await openBook(page);
    await page.getByRole("button", { name: "下载", exact: true }).click();
    await page.getByRole("button", { name: "导出整本听书 MP3", exact: true }).click();
    await page.getByRole("dialog", { name: "整本下载" }).getByRole("button", { name: "开始导出", exact: true }).click();
    await page.getByText(/0 \/ 2 章/).waitFor();
    await page.getByRole("button", { name: "下载任务中心", exact: true }).click();
    const center = page.getByRole("dialog", { name: "下载任务中心" });
    await center.getByText("0 / 2 章", { exact: true }).waitFor();
    for (const width of [480, 520]) {
      await page.setViewportSize({ width, height: 720 });
      assert.equal(await center.evaluate((element) => element.scrollWidth <= element.clientWidth), true, `task center must not overflow at ${width}px`);
    }
    await page.setViewportSize({ width: 1024, height: 720 });
    await center.getByRole("button", { name: "取消任务" }).click();
    await center.getByRole("button", { name: "重新开始任务" }).waitFor();
    await page.evaluate(() => { window.exportedAudioChapters.add("local:test:/mock/Downloads:xiaoxiao:0"); });
    await center.getByRole("button", { name: "重新开始任务" }).click();
    await page.getByText("1 / 2 章", { exact: true }).waitFor();
    await center.getByRole("button", { name: "关闭", exact: true }).click();
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "收藏", exact: true }).click();
    await page.getByRole("button", { name: "下载任务中心", exact: true }).click();
    await page.getByRole("dialog", { name: "下载任务中心" }).waitFor();
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("single-chapter and whole-book text/MP3 downloads support progress, concurrency guards, cancel, breakpoint resume, narrow viewports and close cleanup", async () => {
  const { page, context, errors } = await fixture();
  try {
    await openBook(page);
    await page.getByRole("heading", { name: "第一章 起点" }).waitFor();

    // 1. Local book: 下载 menu disables text downloads ("本地正文已可离线阅读" & "下载整本正文") while enabling MP3 exports!
    await page.getByRole("button", { name: "下载", exact: true }).click();
    assert.equal(await page.getByRole("button", { name: "本地正文已可离线阅读", exact: true }).isDisabled(), true);
    assert.equal(await page.getByRole("button", { name: "下载整本正文", exact: true }).isDisabled(), true);
    assert.equal(await page.getByRole("button", { name: "导出本章听书 MP3", exact: true }).isDisabled(), false);
    assert.equal(await page.getByRole("button", { name: "导出整本听书 MP3", exact: true }).isDisabled(), false);

    // 2. Single-chapter MP3 export dialog: default path, browse button, existing-file error, chunk progress, finish & dismiss!
    await page.getByRole("button", { name: "导出本章听书 MP3", exact: true }).click();
    const mp3Dialog = page.getByRole("dialog", { name: "导出听书 MP3" });
    await mp3Dialog.waitFor();
    const pathInput = mp3Dialog.getByRole("textbox", { name: "保存到（完整路径）" });
    assert.equal(await pathInput.inputValue(), "/mock/Downloads/栖读 - 第一章 起点.mp3");

    await page.evaluate(() => {
      window.existingMp3Paths.add("/mock/Downloads/已存在.mp3");
      window.pickedExportFile = "/mock/Downloads/已存在";
    });
    await mp3Dialog.getByRole("button", { name: "浏览…", exact: true }).click();
    assert.equal(await pathInput.inputValue(), "/mock/Downloads/已存在");
    await mp3Dialog.getByRole("button", { name: "开始导出", exact: true }).click();
    await mp3Dialog.getByRole("alert").filter({ hasText: "文件已存在，请换一个文件名" }).waitFor();

    await pathInput.fill("/mock/Downloads/第一章新导出");
    assert.equal(await mp3Dialog.locator("label button, label input, label select").count(), 0, "labels in Mp3ExportDialog must associate via htmlFor rather than nesting interactive controls");
    await pathInput.press("Enter");
    await page.getByText("正在准备导出…").waitFor();

    // Advance chunk progress 2 / 4 段, verify concurrency guard disables other export actions while running!
    await page.evaluate(() => { window.downloadTaskState.done = 2; window.downloadTaskState.total = 4; });
    await page.getByText("2 / 4 段").waitFor();
    await page.getByRole("button", { name: "下载", exact: true }).click();
    assert.equal(await page.getByRole("button", { name: "导出本章听书 MP3", exact: true }).isDisabled(), true);
    assert.equal(await page.getByRole("button", { name: "导出整本听书 MP3", exact: true }).isDisabled(), true);
    await page.keyboard.press("Escape");

    await page.evaluate(() => {
      window.existingMp3Paths.add("/mock/Downloads/第一章新导出.mp3");
      window.downloadTaskState.status = "finished";
      window.downloadTaskState.done = 4;
      window.downloadTaskState.message = "已保存：/mock/Downloads/第一章新导出.mp3";
    });
    await page.getByText("已保存：/mock/Downloads/第一章新导出.mp3").waitFor();
    await page.locator(".download-task-bar").getByRole("button", { name: "关闭", exact: true }).click();
    assert.equal(await page.locator(".download-task-bar").count(), 0);

    // 3. Whole-book MP3 export on local book: cancel during holdDownloadCancel (`正在取消…`), preserve chapter 0, then resume from 1 / 2 章!
    await page.getByRole("button", { name: "下载", exact: true }).click();
    await page.getByRole("button", { name: "导出整本听书 MP3", exact: true }).click();
    const bookAudioDialog = page.getByRole("dialog", { name: "整本下载" });
    await bookAudioDialog.waitFor();
    await bookAudioDialog.getByText("选择同一目录和音色可继续未完成的导出").waitFor();
    await page.evaluate(() => { window.pickedExportFolder = "/mock/AudioOut"; window.holdDownloadCancel = true; });
    await bookAudioDialog.getByRole("button", { name: "浏览…", exact: true }).click();
    assert.equal(await bookAudioDialog.getByRole("textbox", { name: "保存到（文件夹路径）" }).inputValue(), "/mock/AudioOut");
    await bookAudioDialog.getByRole("button", { name: "开始导出", exact: true }).click();
    await page.getByText("0 / 2 章").waitFor();
    await page.evaluate(() => {
      window.exportedAudioChapters.add("local:test:/mock/AudioOut:xiaoxiao:0");
      window.downloadTaskState.done = 1;
    });
    await page.getByText("1 / 2 章").waitFor();
    await page.getByRole("button", { name: "取消任务", exact: true }).click();
    const cancellingBtn = page.getByRole("button", { name: "正在取消…", exact: true });
    await cancellingBtn.waitFor();
    assert.equal(await cancellingBtn.isDisabled(), true);
    await page.evaluate(() => {
      window.holdDownloadCancel = false;
      window.downloadTaskState.status = "cancelled";
      window.downloadTaskState.cancelling = false;
      window.downloadTaskState.error = "任务已取消，已完成的章节已保留。";
    });
    await page.getByText(/任务已取消，已完成的章节已保留。/).waitFor();
    await page.getByText(/可重新开始任务，继续未完成的章节。/).waitFor();

    // Resume whole-book MP3 export with same folder & voice -> starts immediately at 1 / 2 章!
    await page.getByRole("button", { name: "下载", exact: true }).click();
    await page.getByRole("button", { name: "导出整本听书 MP3", exact: true }).click();
    await bookAudioDialog.getByRole("textbox", { name: "保存到（文件夹路径）" }).fill("/mock/AudioOut");
    await bookAudioDialog.getByRole("button", { name: "开始导出", exact: true }).click();
    await page.getByText("1 / 2 章").waitFor();
    await page.evaluate(() => {
      window.downloadTaskState.status = "finished";
      window.downloadTaskState.done = 2;
      window.downloadTaskState.message = "整本听书已导出：/mock/AudioOut/栖读 - 测试手记 - xiaoxiao";
    });
    await page.getByText("整本听书已导出：/mock/AudioOut/栖读 - 测试手记 - xiaoxiao").waitFor();

    // 4. Online Hongguo book: single-chapter text download + non-blocking whole-book text download across scenes + breakpoint resume!
    // Note: intentionally keep the previous finished banner open until we test the slow start_book_text_download dismiss race!
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "发现", exact: true }).click();
    await page.getByRole("button", { name: "小说搜索", exact: true }).click();
    const searchInput = page.getByRole("textbox", { name: "搜索红果小说" });
    await searchInput.fill("渡江");
    await searchInput.press("Enter");
    await page.getByRole("button", { name: "查看《渡江录》详情" }).click();
    await page.getByRole("button", { name: "开始阅读" }).click();
    await page.getByRole("heading", { name: "第一章 雾起" }).waitFor();

    // Closing Mp3ExportDialog via Escape restores focus to the 下载 toolbar button and keeps it after Radix FocusScope cleanup (Minor #1)!
    await page.getByRole("button", { name: "下载", exact: true }).click();
    await page.getByRole("button", { name: "导出本章听书 MP3", exact: true }).click();
    await page.getByRole("dialog", { name: "导出听书 MP3" }).waitFor();
    await page.keyboard.press("Escape");
    await page.waitForTimeout(30);
    assert.equal(await page.evaluate(() => document.activeElement?.getAttribute("aria-label")), "下载", "closing MP3 dialog must restore focus to 下载 button");

    // While 下载 menu is open, ArrowRight must NOT switch chapters (`anyModalOrPopoverOpen` guard)!
    await page.getByRole("heading", { name: "第一章 雾起" }).focus();
    await page.getByRole("button", { name: "下载", exact: true }).click();
    await page.keyboard.press("ArrowRight");
    assert.equal(await page.getByRole("heading", { name: "第一章 雾起" }).count(), 1);

    // Late single-chapter download completing AFTER switching chapters must NOT leak stale notice onto Chapter 2 (Important #3)!
    await page.evaluate(() => { window.pauseOfflineChapter = true; });
    await page.getByRole("button", { name: "下载本章正文", exact: true }).click();
    await page.waitForFunction(() => window.offlineChapterJobs.length === 1);
    await page.getByRole("button", { name: "下一章", exact: true }).click();
    await page.getByRole("heading", { name: "第二章 归舟" }).waitFor();
    await page.evaluate(() => { window.pauseOfflineChapter = false; window.offlineChapterJobs.splice(0).forEach((fn) => fn()); });
    await page.waitForTimeout(80);
    assert.equal(await page.getByText("本章正文已下载，可从书架离线阅读。").count(), 0, "stale Chapter 1 download notice must not appear on Chapter 2");
    await page.getByRole("button", { name: "上一章", exact: true }).click();
    await page.getByRole("heading", { name: "第一章 雾起" }).waitFor();
    await page.getByRole("button", { name: "下一章", exact: true }).click();
    await page.getByRole("heading", { name: "第二章 归舟" }).waitFor();

    // Start whole-book text download while slow IPC is in flight + prior finished banner is dismissed -> must guard duplicate clicks and never drop running snapshot!
    await page.evaluate(() => { window.pauseStartBookText = true; });
    await page.getByRole("button", { name: "下载", exact: true }).click();
    await page.getByRole("button", { name: "下载整本正文", exact: true }).click();
    await page.waitForFunction(() => (window.startBookTextJobs?.length ?? 0) === 1);
    await page.getByRole("button", { name: "下载", exact: true }).click();
    assert.equal(await page.getByRole("button", { name: "下载整本正文", exact: true }).isDisabled(), true, "in-flight start_book_text_download must disable duplicate clicks");
    assert.equal(await page.getByRole("button", { name: "导出本章听书 MP3", exact: true }).isDisabled(), true, "in-flight start_book_text_download must disable audio export clicks");
    await page.keyboard.press("Escape");
    await page.locator(".download-task-bar").getByRole("button", { name: "关闭", exact: true }).click();
    await page.evaluate(() => {
      window.pauseStartBookText = false;
      window.startBookTextJobs.splice(0).forEach((fn) => fn());
    });
    await page.getByText("1 / 2 章").waitFor();

    // Single-chapter download notice MUST still render alongside a non-idle batch task (Important #3)!
    await page.getByRole("button", { name: "下载", exact: true }).click();
    await page.getByRole("button", { name: "下载本章正文", exact: true }).click();
    await page.getByText("本章正文已下载，可从书架离线阅读。").waitFor();
    assert.equal(await page.getByText(/1 \/ 2 章/).count(), 1, "batch progress remains visible alongside chapter notice");

    // Narrow toolbar & open download-task-bar overflow checks across 480px, 520px, 660px, 661px, and 1024px + Focus Mode & Escape layering (Minor #4)!
    for (const width of [480, 520, 660, 661, 1024]) {
      await page.setViewportSize({ width, height: 720 });
      const toolbarFits = await page.locator(".toolbar").evaluate((el) => el.scrollWidth <= el.clientWidth);
      const barFits = await page.locator(".download-task-bar").evaluate((el) => el.scrollWidth <= el.clientWidth);
      assert.equal(toolbarFits, true, `toolbar must not overflow at ${width}px`);
      assert.equal(barFits, true, `download-task-bar must not overflow at ${width}px`);
    }

    // Focus Mode hides download-task-bar & closes open 下载 menu, Escape exits Focus Mode and restores download-task-bar!
    await page.getByRole("button", { name: "下载", exact: true }).click();
    await page.keyboard.press("F11");
    assert.equal(await page.locator(".download-task-bar").count(), 0, "focus mode hides header download bar without cancelling task");
    await page.keyboard.press("Escape");
    await page.getByText(/1 \/ 2 章/).waitFor();

    // Switch to 收藏 scene while batch job is running -> non-blocking progress bar stays visible on shelf!
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "收藏", exact: true }).click();
    await page.getByText(/1 \/ 2 章/).waitFor();

    // Window close invokes bounded download_task_shutdown before destroying window (Important #2)!
    await page.evaluate(() => window.triggerClose());
    await page.waitForFunction(() => window.destroyed === true);
    const shutdownIdx = await page.evaluate(() => calls.findIndex((c) => c.command === "download_task_shutdown"));
    const destroyIdx = await page.evaluate(() => calls.findIndex((c) => c.command === "plugin:window|destroy"));
    assert.equal(shutdownIdx >= 0 && shutdownIdx < destroyIdx, true, "window close must await download_task_shutdown before destroy");
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("reader more menu opens About with privacy and shortcut details and restores focus on Escape", async () => {
  const { page, context, errors } = await fixture();
  try {
    await openBook(page);
    const more = page.getByRole("button", { name: "更多", exact: true });
    await more.click();
    await page.getByRole("button", { name: "关于栖读", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "关于栖读" });
    await dialog.waitFor();
    await dialog.getByText("版本：0.3.0", { exact: true }).waitFor();
    await dialog.getByText(/隐私/).waitFor();
    await dialog.getByText(/快捷键/).waitFor();
    await page.keyboard.press("Escape");
    await dialog.waitFor({ state: "hidden" });
    assert.equal(await page.evaluate(() => document.activeElement?.getAttribute("aria-label")), "更多");
    await page.evaluate(() => window.triggerClose());
    await page.waitForFunction(() => window.destroyed);
    assert.ok(await page.evaluate(() => calls.some((call) => call.command === "heatmap_shutdown")));
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("only chapter-end Next marks read automatically; arrow navigation does not, and More toggles it manually", async () => {
  const { page, context, errors } = await fixture();
  try {
    await page.evaluate(() => { window.threeChapters = true; });
    await openBook(page);
    await page.getByRole("button", { name: "下一章", exact: true }).click();
    await page.getByRole("heading", { name: "第二章 渡口" }).waitFor();
    await page.waitForFunction(() => fixture.read_chapters?.["local:test"]?.includes("local-chapter:0"));
    await page.keyboard.press("ArrowRight");
    await page.waitForFunction(() => document.querySelector(".chapter h1")?.textContent === "第三章 远行");
    assert.equal(await page.evaluate(() => fixture.read_chapters?.["local:test"]?.includes("local-chapter:1") ?? false), false);

    await page.getByRole("button", { name: "更多", exact: true }).click();
    await page.getByRole("button", { name: "标记本章已读", exact: true }).click();
    await page.waitForFunction(() => fixture.read_chapters?.["local:test"]?.includes("local-chapter:2"));
    await page.getByRole("button", { name: "更多", exact: true }).click();
    await page.getByRole("button", { name: "撤销本章已读", exact: true }).click();
    await page.waitForFunction(() => !fixture.read_chapters?.["local:test"]?.includes("local-chapter:2"));
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("AI settings keep unsaved drafts private, probe without chapter text, save endpoint, and heatmap jumps by chapter id", async () => {
  const { page, context, errors } = await fixture();
  try {
    await page.evaluate(() => { window.threeChapters = true; });
    await openBook(page);
    await page.getByRole("button", { name: "更多", exact: true }).click();
    await page.getByRole("button", { name: "系统设置", exact: true }).click();
    let settings = page.getByRole("dialog", { name: "系统设置 · AI 模型" });
    await settings.waitFor();
    await settings.getByRole("textbox", { name: "API 基础地址" }).fill("https://api.example.test/v1");
    await settings.getByRole("textbox", { name: "模型名称" }).fill("fixture-model");
    await settings.getByRole("textbox", { name: "API Key" }).fill("fixture-secret");
    await settings.getByRole("button", { name: "测试连接（不发送小说正文）", exact: true }).click();
    await settings.getByText("连接测试通过", { exact: true }).waitFor();
    assert.equal(await page.evaluate(() => window.fixture.ai_config), undefined, "probing must not save settings");
    assert.deepEqual(await page.evaluate(() => Object.keys(window.aiProbeConfig).sort()), ["api_key", "base_url", "model"]);
    assert.equal(await page.evaluate(() => JSON.stringify(window.aiProbeConfig).includes("第0段")), false);
    await page.keyboard.press("Escape");
    await settings.waitFor({ state: "hidden" });

    await page.getByRole("button", { name: "更多", exact: true }).click();
    await page.getByRole("button", { name: "系统设置", exact: true }).click();
    settings = page.getByRole("dialog", { name: "系统设置 · AI 模型" });
    await settings.waitFor();
    assert.equal(await settings.getByRole("textbox", { name: "API Key" }).inputValue(), "", "closing an unsaved draft must discard it");
    await settings.getByRole("textbox", { name: "API 基础地址" }).fill("https://api.example.test/v1");
    await settings.getByRole("textbox", { name: "模型名称" }).fill("fixture-model");
    await settings.getByRole("textbox", { name: "API Key" }).fill("fixture-secret");
    await settings.getByRole("button", { name: "保存", exact: true }).click();
    await settings.waitFor({ state: "hidden" });

    await page.getByRole("button", { name: "更多", exact: true }).click();
    await page.getByRole("button", { name: "章节热力图", exact: true }).click();
    const heatmap = page.getByRole("dialog", { name: "章节热力图 · 测试手记" });
    await heatmap.getByText("发送到：https://api.example.test/v1/chat/completions", { exact: true }).waitFor();
    await page.keyboard.press("Escape");
    await page.getByRole("button", { name: "更多", exact: true }).click();
    await page.getByRole("button", { name: "标记本章已读", exact: true }).click();
    await page.getByRole("button", { name: "更多", exact: true }).click();
    await page.getByRole("button", { name: "章节热力图", exact: true }).click();
    await page.getByRole("button", { name: "分析已读章节", exact: true }).click();
    await heatmap.getByRole("button", { name: "张力 3/5", exact: true }).waitFor();
    await heatmap.getByRole("button", { name: "跳转到《第一章 起点》", exact: true }).click();
    await page.getByRole("heading", { name: "第一章 起点" }).waitFor();
    assert.ok(await page.evaluate(() => calls.some((call) => call.command === "heatmap_start")));
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("heatmap exposes all states, five score levels, cancellation notice, and stays within narrow themed dialogs", async () => {
  const { page, context, errors } = await fixture();
  try {
    await page.evaluate(() => {
      window.fixture.ai_config = { base_url: "https://api.example.test/v1", model: "fixture-model", api_key: "" };
      const states = ["rated", "rated", "rated", "rated", "rated", "unread", "pending", "missing", "failed", "too_long"];
      window.heatmapSnapshotOverride = {
        book_id: "local:test",
        configured: true,
        endpoint: "https://api.example.test/v1/chat/completions",
        running: false,
        completed: 3,
        skipped: 2,
        failed: 1,
        chapters: states.map((status, index) => ({
          id: `chapter-${index}`,
          title: `热力图章节${index + 1}`,
          is_read: status !== "unread",
          status,
          ...(status === "rated" ? { score: index + 1 } : {}),
        })),
      };
    });
    await openBook(page);
    await page.getByRole("button", { name: "更多", exact: true }).click();
    await page.getByRole("button", { name: "章节热力图", exact: true }).click();
    const heatmap = page.getByRole("dialog", { name: "章节热力图 · 测试手记" });
    await heatmap.getByText("完成 3 · 跳过 2 · 失败 1", { exact: true }).waitFor();
    for (const status of ["未读", "待分析", "缺正文", "分析失败", "正文过长，未分析"]) {
      await heatmap.getByText(status, { exact: true }).waitFor();
    }
    for (let score = 1; score <= 5; score++) {
      const scored = heatmap.getByRole("button", { name: `张力 ${score}/5`, exact: true });
      await scored.waitFor();
      assert.ok(await scored.evaluate((button) => button.classList.contains(`heatmap-score-${button.getAttribute("aria-label").match(/\d/)[0]}`)));
    }
    for (const width of [480, 520, 660, 661, 1024]) {
      await page.setViewportSize({ width, height: 720 });
      for (const theme of ["paper", "night"]) {
        await page.evaluate((value) => { document.documentElement.dataset.theme = value; }, theme);
        const overflow = await page.evaluate(() => ({
          width: document.documentElement.scrollWidth,
          toolbar: [...document.querySelector(".toolbar").children].map((el) => `${el.className}:${Math.round(el.getBoundingClientRect().left)}-${Math.round(el.getBoundingClientRect().right)}:${el.scrollWidth}/${el.clientWidth}`),
          elements: [...document.querySelectorAll("body *")].filter((el) => {
            const rect = el.getBoundingClientRect();
            return rect.width && (rect.left < -1 || rect.right > innerWidth + 1);
          }).slice(0, 8).map((el) => `${el.tagName.toLowerCase()}.${el.className?.baseVal ?? el.className}:${Math.round(el.getBoundingClientRect().left)}-${Math.round(el.getBoundingClientRect().right)}`),
        }));
        assert.ok(overflow.width <= width, `document overflowed at ${width}px in ${theme} theme: ${JSON.stringify(overflow)}`);
        assert.ok(await page.locator(".toolbar").evaluate((el) => el.scrollWidth <= el.clientWidth), `toolbar overflowed at ${width}px in ${theme} theme`);
        assert.ok(await heatmap.evaluate((el) => el.scrollWidth <= el.clientWidth), `dialog overflowed at ${width}px in ${theme} theme`);
      }
    }
    await page.keyboard.press("Escape");
    await page.evaluate(() => {
      window.heatmapSnapshotOverride = null;
      window.holdHeatmap = true;
      window.fixture.read_chapters["local:test"] = ["local-chapter:0"];
    });
    await page.getByRole("button", { name: "更多", exact: true }).click();
    await page.getByRole("button", { name: "章节热力图", exact: true }).click();
    await page.getByRole("button", { name: "分析已读章节", exact: true }).click();
    await page.getByRole("button", { name: "取消", exact: true }).waitFor();
    await page.getByRole("button", { name: "取消", exact: true }).click();
    await heatmap.getByText("已取消；已发送的请求无法撤回", { exact: true }).waitFor();
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("weekly reading report dialog switches weeks, handles empty/subminute/error states, wires reader activity signals without programmatic false positives, and fits narrow viewports", async () => {
  const { page, context, errors } = await fixture();
  try {
    await page.goto(url);
    await page.bringToFront();

    // 1. Shelf 阅读周报 opens on 本周 by default, shows empty state & 7 days, retries errors, and switches to 上周!
    const reportTrigger = page.getByRole("button", { name: "阅读周报", exact: true });
    await reportTrigger.waitFor();
    await page.evaluate(() => { window.failWeeklyReport = true; });
    await reportTrigger.click();
    const dialog = page.getByRole("dialog", { name: "阅读周报" });
    await dialog.waitFor();
    await dialog.getByRole("alert").filter({ hasText: "fixture weekly report failed" }).waitFor();

    await page.evaluate(() => { window.failWeeklyReport = false; });
    await dialog.getByRole("button", { name: "重试", exact: true }).click();
    await dialog.getByText("2026-11-30 至 2026-12-06", { exact: true }).waitFor();
    await dialog.getByText("总时长 0 分钟", { exact: true }).waitFor();
    await dialog.getByText("阅读天数 0 天", { exact: true }).waitFor();
    await dialog.getByText("阅读 0 分钟 · 朗读 0 分钟", { exact: true }).waitFor();
    await dialog.getByText("暂无记录", { exact: true }).waitFor();
    assert.equal(await dialog.locator(".weekly-day-list li").count(), 7);

    await dialog.getByRole("button", { name: "上周", exact: true }).click();
    await dialog.getByText("2026-11-23 至 2026-11-29", { exact: true }).waitFor();
    await dialog.getByText("总时长 1 小时 5 分钟", { exact: true }).waitFor();
    await dialog.getByText("阅读天数 2 天", { exact: true }).waitFor();
    await dialog.getByText("阅读 不到 1 分钟 · 朗读 1 小时 5 分钟", { exact: true }).waitFor();
    assert.equal(await dialog.getByText("暂无记录", { exact: true }).count(), 0);
    await dialog.getByText("上周已移除的书 · 1 小时 5 分钟").waitFor();
    await dialog.getByText("测试手记 · 不到 1 分钟").waitFor();

    // Narrow viewport & night theme checks on dialog and shelf tools!
    for (const width of [480, 520, 1024]) {
      await page.setViewportSize({ width, height: 720 });
      const dialogFits = await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth + 1);
      const shelfFits = await page.locator(".workspace").evaluate((el) => el.scrollWidth <= el.clientWidth);
      assert.equal(dialogFits, true, `weekly report dialog must not overflow horizontally at ${width}px`);
      assert.equal(shelfFits, true, `shelf workspace must not overflow horizontally at ${width}px`);
    }

    // Escape closes dialog and returns focus to 阅读周报 button; reopening resets back to 本周!
    await page.keyboard.press("Escape");
    await page.waitForTimeout(30);
    assert.equal(await page.evaluate(() => document.activeElement?.textContent?.trim()), "阅读周报");
    await reportTrigger.click();
    await dialog.getByText("2026-11-30 至 2026-12-06", { exact: true }).waitFor();
    await page.keyboard.press("Escape");

    // 2. Reader activity signals: foreground open, programmatic restore & followSpoken ignored, blur/focus, human scroll, scene leave, close flush!
    await page.setViewportSize({ width: 1024, height: 720 });
    await page.evaluate(() => {
      window.fixture.books[0].position = { item_id: "local-chapter:0", chapter_title: "第一章 起点", scroll: 900, text_anchor: null };
      localStorage.setItem("fixture", JSON.stringify(window.fixture));
      window.observedActivities = [];
    });
    await page.reload();
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
    await page.getByRole("button", { name: "继续阅读《测试手记》", exact: true }).click();
    await page.getByRole("heading", { name: "第一章 起点" }).waitFor();
    await page.waitForTimeout(100);

    // Programmatic restore scrolled to ~900px, but must NOT emit human_scroll: true!
    const afterOpen = await page.evaluate(() => window.observedActivities ?? []);
    assert.ok(afterOpen.some((a) => a.visible === true && a.focused === true && a.book_id === "local:test" && a.chapter_id === "local-chapter:0"));
    assert.equal(afterOpen.some((a) => a.human_scroll === true), false, "programmatic position restore must not emit human_scroll");

    // Read-aloud followSpoken programmatic scroll must NOT emit human_scroll: true!
    await page.getByRole("button", { name: "听书", exact: true }).click();
    await page.getByText("正在朗读", { exact: true }).waitFor();
    await page.evaluate(() => {
      window.observedActivities = [];
      const ps = [...document.querySelectorAll(".chapter-text p")];
      const enc = new TextEncoder();
      const start = ps.slice(0, 28).reduce((sum, p) => sum + enc.encode(p.textContent).length + 1, 0);
      const end = start + enc.encode(ps[28].textContent).length;
      window.readAloudState.active_range = { start, end };
    });
    await page.waitForTimeout(260);
    assert.equal(await page.evaluate(() => (window.observedActivities ?? []).some((a) => a.human_scroll === true)), false, "followSpoken auto-scroll must not emit human_scroll");
    await page.getByRole("button", { name: "停止", exact: true }).click();

    // Window blur -> focused: false; Window focus -> focused: true, human_scroll: false!
    await page.evaluate(() => {
      window.observedActivities = [];
      window.dispatchEvent(new Event("blur"));
    });
    await page.waitForFunction(() => (window.observedActivities ?? []).some((a) => a.visible === true && a.focused === false));
    await page.evaluate(() => {
      window.observedActivities = [];
      window.dispatchEvent(new Event("focus"));
    });
    await page.waitForFunction(() => (window.observedActivities ?? []).some((a) => a.visible === true && a.focused === true));
    assert.equal(await page.evaluate(() => (window.observedActivities ?? []).some((a) => a.human_scroll === true)), false, "refocus alone must not emit human_scroll");

    // Real human wheel scroll emits human_scroll: true!
    await page.evaluate(() => { window.observedActivities = []; });
    const box = await page.locator(".workspace").boundingBox();
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.wheel(0, -180);
    await page.waitForFunction(() => (window.observedActivities ?? []).some((a) => a.human_scroll === true && a.visible === true && a.focused === true));

    // Leaving reader to 收藏 emits visible: false and flushes reading stats!
    await page.evaluate(() => { window.observedActivities = []; window.readingStatsFlushCount = 0; });
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "收藏", exact: true }).click();
    await page.waitForFunction(() => (window.observedActivities ?? []).some((a) => a.visible === false));
    await page.waitForFunction(() => (window.readingStatsFlushCount ?? 0) >= 1);

    // Window close invokes reading_stats_flush before window destroy!
    await page.evaluate(() => window.triggerClose());
    await page.waitForFunction(() => window.destroyed === true);
    const flushIdx = await page.evaluate(() => calls.findLastIndex((c) => c.command === "reading_stats_flush"));
    const destroyIdx = await page.evaluate(() => calls.findLastIndex((c) => c.command === "plugin:window|destroy"));
    assert.equal(flushIdx >= 0 && flushIdx < destroyIdx, true, "window close must flush reading stats before destroy");
    assert.deepEqual(errors, []);
  } finally { await context.close(); }
});

test("chapter summary panel stays non-modal, never auto-sends, supports settings flow, cancel, safe regenerate, empty characters, quick chapter nav, Escape priority, and narrow viewports", async () => {
  const { page, context, errors } = await fixture();
  try {
    await page.evaluate(() => { window.threeChapters = true; });
    await openBook(page);

    const toggle = page.getByRole("button", { name: "本章总结", exact: true });
    await toggle.click();
    assert.equal(await toggle.getAttribute("aria-pressed"), "true");
    const panel = page.getByRole("complementary", { name: "本章总结" });
    await panel.waitFor();

    // Never auto-sends on panel open
    assert.equal(
      await page.evaluate(() => calls.filter((c) => c.command === "chapter_summary_start").length),
      0
    );

    // Unconfigured -> open AI settings -> Escape without saving closes modal first & restores focus to "前往系统设置"
    await panel.getByRole("button", { name: "前往系统设置", exact: true }).click();
    const settings = page.getByRole("dialog", { name: "系统设置 · AI 模型" });
    await settings.waitFor();
    await page.keyboard.press("Escape");
    await settings.waitFor({ state: "hidden" });
    await panel.waitFor();
    await page.waitForFunction(() => document.activeElement?.textContent?.trim() === "前往系统设置");

    // Reopen AI settings -> save -> dialog auto-closes, refreshes to ready & focuses "生成本章总结" without auto-sending
    await panel.getByRole("button", { name: "前往系统设置", exact: true }).click();
    await settings.waitFor();
    await settings.getByLabel("API 基础地址").fill("http://127.0.0.1:11434/v1");
    await settings.getByLabel("模型名称").fill("qwen2.5");
    await settings.getByRole("button", { name: "保存", exact: true }).click();
    await settings.waitFor({ state: "hidden" });

    await panel.waitFor();
    const generateBtn = panel.getByRole("button", { name: "生成本章总结", exact: true });
    await generateBtn.waitFor();
    await page.waitForFunction(() => document.activeElement?.textContent?.trim() === "生成本章总结");
    await panel.getByText("模型端点：http://127.0.0.1:11434/v1/chat/completions", { exact: true }).waitFor();
    assert.equal(
      await page.evaluate(() => calls.filter((c) => c.command === "chapter_summary_start").length),
      0
    );

    // Cancel in-flight summary
    await page.evaluate(() => { window.holdSummary = true; });
    await generateBtn.click();
    await panel.getByText("正在提炼本章脉络…", { exact: true }).waitFor();
    await panel.getByRole("button", { name: "取消", exact: true }).click();
    await panel.getByText("已取消；已发送的请求无法撤回", { exact: true }).waitFor();

    // Generate structured summary card via in-flight polling completion (climax -> "高潮冲突" with heatmap-score-5, non-empty characters renders "出场人物动向")
    await panel.getByRole("button", { name: "生成本章总结", exact: true }).click();
    await panel.getByText("正在提炼本章脉络…", { exact: true }).waitFor();
    await page.evaluate(() => {
      window.holdSummary = false;
      window.summaryRunning = false;
      window.summaryRecords["local:test/local-chapter:0/http://127.0.0.1:11434/v1/qwen2.5"] = {
        pacing: "climax",
        headline: "第一章 起点：沈砚夜探渡口暗桩",
        events: ["沈砚提空书箱走下石阶", "青竹伞客三声梆子试探"],
        characters: [{ name: "沈砚", action: "以空书箱试探江面暗哨" }],
      };
    });
    const climaxBadge = panel.getByText("高潮冲突", { exact: true });
    await climaxBadge.waitFor();
    assert.equal(await climaxBadge.evaluate((el) => el.classList.contains("heatmap-score-5")), true);
    assert.equal(
      await page.evaluate(() => calls.findLast((c) => c.command === "chapter_summary_start")?.args?.force),
      false
    );
    await panel.getByText("第一章 起点：沈砚夜探渡口暗桩", { exact: true }).waitFor();
    await panel.getByText("沈砚提空书箱走下石阶", { exact: true }).waitFor();
    await panel.getByText("青竹伞客三声梆子试探", { exact: true }).waitFor();
    await panel.getByRole("region", { name: "出场人物动向", exact: true }).waitFor();
    await panel.getByText("沈砚", { exact: true }).waitFor();
    await panel.getByText("以空书箱试探江面暗哨", { exact: true }).waitFor();

    // Failed force=true regenerate preserves existing summary card
    await page.evaluate(() => { window.failSummary = true; });
    await panel.getByRole("button", { name: "重新生成", exact: true }).click();
    await panel.getByRole("alert").filter({ hasText: "模型服务连接失败" }).waitFor();
    assert.equal(
      await page.evaluate(() => calls.findLast((c) => c.command === "chapter_summary_start")?.args?.force),
      true
    );
    await panel.getByText("高潮冲突", { exact: true }).waitFor();
    await panel.getByText("第一章 起点：沈砚夜探渡口暗桩", { exact: true }).waitFor();
    await panel.getByText("以空书箱试探江面暗哨", { exact: true }).waitFor();
    await page.evaluate(() => { window.failSummary = false; });

    // Settings cache-scope awareness: changing model switches cache scope without auto-sending; restoring model hits cache
    const startCountBeforeScopeSwitch = await page.evaluate(
      () => calls.filter((c) => c.command === "chapter_summary_start").length
    );
    await page.getByRole("button", { name: "更多", exact: true }).click();
    await page.getByRole("button", { name: "系统设置", exact: true }).click();
    await settings.waitFor();
    await settings.getByLabel("模型名称").fill("qwen2.5-coder");
    await settings.getByRole("button", { name: "保存", exact: true }).click();
    await settings.waitFor({ state: "hidden" });
    await panel.getByRole("button", { name: "生成本章总结", exact: true }).waitFor();
    assert.equal(
      await page.evaluate(() => calls.filter((c) => c.command === "chapter_summary_start").length),
      startCountBeforeScopeSwitch
    );

    await page.getByRole("button", { name: "更多", exact: true }).click();
    await page.getByRole("button", { name: "系统设置", exact: true }).click();
    await settings.waitFor();
    await settings.getByLabel("模型名称").fill("qwen2.5");
    await settings.getByRole("button", { name: "保存", exact: true }).click();
    await settings.waitFor({ state: "hidden" });
    await panel.getByText("第一章 起点：沈砚夜探渡口暗桩", { exact: true }).waitFor();
    assert.equal(
      await page.evaluate(() => calls.filter((c) => c.command === "chapter_summary_start").length),
      startCountBeforeScopeSwitch
    );

    // Quick chapter nav: next chapter does NOT auto-send; empty characters: [] hides "出场人物动向"
    const startCountBeforeNav = await page.evaluate(
      () => calls.filter((c) => c.command === "chapter_summary_start").length
    );
    await panel.getByRole("button", { name: "下一章", exact: true }).click();
    await page.getByRole("heading", { name: "第二章 渡口", level: 1 }).waitFor();
    await panel.getByRole("button", { name: "生成本章总结", exact: true }).waitFor();
    assert.equal(
      await page.evaluate(() => calls.filter((c) => c.command === "chapter_summary_start").length),
      startCountBeforeNav
    );

    await page.evaluate(() => { window.emptySummaryCharacters = true; });
    await panel.getByRole("button", { name: "生成本章总结", exact: true }).click();
    const plotBadge = panel.getByText("主线推进", { exact: true });
    await plotBadge.waitFor();
    assert.equal(await plotBadge.evaluate((el) => el.classList.contains("heatmap-score-4")), true);
    await panel.getByText("第二章 渡口：沈砚夜探渡口暗桩", { exact: true }).waitFor();
    assert.equal(await panel.getByText("出场人物动向").count(), 0);
    assert.equal(await panel.locator('[aria-label="出场人物动向"]').count(), 0);
    await page.evaluate(() => { window.emptySummaryCharacters = false; });

    // Navigating to uncached chapter 3 and back to cached chapter 1 never auto-sends
    const startCountAfterCh2 = await page.evaluate(
      () => calls.filter((c) => c.command === "chapter_summary_start").length
    );
    await panel.getByRole("button", { name: "下一章", exact: true }).click();
    await page.getByRole("heading", { name: "第三章 远行", level: 1 }).waitFor();
    await panel.getByRole("button", { name: "生成本章总结", exact: true }).waitFor();
    assert.equal(
      await page.evaluate(() => calls.filter((c) => c.command === "chapter_summary_start").length),
      startCountAfterCh2
    );

    await panel.getByRole("button", { name: "上一章", exact: true }).click();
    await page.getByRole("heading", { name: "第二章 渡口", level: 1 }).waitFor();
    await panel.getByRole("button", { name: "上一章", exact: true }).click();
    await page.getByRole("heading", { name: "第一章 起点", level: 1 }).waitFor();
    await panel.getByText("第一章 起点：沈砚夜探渡口暗桩", { exact: true }).waitFor();
    await panel.getByRole("region", { name: "出场人物动向", exact: true }).waitFor();
    assert.equal(
      await page.evaluate(() => calls.filter((c) => c.command === "chapter_summary_start").length),
      startCountAfterCh2
    );

    // Non-modal verification: workspace not inert, workspace scrolls freely, ArrowRight & ArrowLeft flip chapters, Catalog Escape priority works
    assert.equal(await page.evaluate(() => Boolean(document.body.inert)), false);
    const workspace = page.locator(".workspace");
    const wsBox = await workspace.boundingBox();
    await page.mouse.move(wsBox.x + 120, wsBox.y + 200);
    await page.mouse.wheel(0, 320);
    await page.waitForFunction(() => document.querySelector(".workspace").scrollTop > 100);
    await panel.waitFor();

    await page.locator(".chapter h1").click();
    await page.keyboard.press("ArrowRight");
    await page.getByRole("heading", { name: "第二章 渡口", level: 1 }).waitFor();
    await panel.getByText("第二章 渡口：沈砚夜探渡口暗桩", { exact: true }).waitFor();
    await page.keyboard.press("ArrowLeft");
    await page.getByRole("heading", { name: "第一章 起点", level: 1 }).waitFor();
    await panel.getByText("第一章 起点：沈砚夜探渡口暗桩", { exact: true }).waitFor();

    await panel.getByRole("button", { name: "目录", exact: true }).click();
    const catalogDialog = page.getByRole("dialog", { name: "目录" });
    await catalogDialog.waitFor();
    await page.keyboard.press("Escape");
    await catalogDialog.waitFor({ state: "hidden" });
    await panel.waitFor();

    await page.keyboard.press("ControlOrMeta+f");
    const findInput = page.getByRole("textbox", { name: "查找正文" });
    await findInput.waitFor();
    await page.keyboard.press("Escape");
    await findInput.waitFor({ state: "hidden" });
    await panel.waitFor();

    // Responsive zero-overflow across desktop docked and narrow overlay breakpoints (with populated summary card)
    for (const width of [480, 520, 660, 661, 720, 1024]) {
      await page.setViewportSize({ width, height: 720 });
      const position = await panel.evaluate((el) => getComputedStyle(el).position);
      if (width <= 760) {
        assert.equal(position, "absolute", `expected overlay position at ${width}px`);
      } else {
        assert.notEqual(position, "absolute", `expected docked grid position at ${width}px`);
      }
      for (const theme of ["paper", "night"]) {
        await page.evaluate((value) => { document.documentElement.dataset.theme = value; }, theme);
        assert.ok(
          await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth),
          `document overflowed at ${width}px in ${theme}`
        );
        assert.ok(
          await page.locator(".toolbar").evaluate((el) => el.scrollWidth <= el.clientWidth),
          `toolbar overflowed at ${width}px in ${theme}`
        );
        assert.ok(
          await panel.evaluate((el) => el.scrollWidth <= el.clientWidth),
          `summary panel overflowed at ${width}px in ${theme}`
        );
      }
    }

    // Pathological unbroken Latin text in summary events still wraps without overflowing at 480px
    await page.setViewportSize({ width: 480, height: 720 });
    await panel.locator(".summary-events li").first().evaluate((el) => {
      el.textContent = "UnbrokenSummaryToken".repeat(12);
    });
    assert.ok(
      await panel.evaluate((el) => el.scrollWidth <= el.clientWidth),
      "unbroken Latin event text overflowed summary panel at 480px"
    );
    await page.setViewportSize({ width: 1000, height: 720 });

    // Escape closes summary panel and returns focus to toolbar Sparkles button
    await page.keyboard.press("Escape");
    await panel.waitFor({ state: "hidden" });
    await page.waitForFunction(() => document.activeElement?.getAttribute("aria-label") === "本章总结");
    assert.equal(await toggle.getAttribute("aria-pressed"), "false");

    // F11 focus mode closes summary panel
    await toggle.click();
    await panel.waitFor();
    await page.keyboard.press("F11");
    await panel.waitFor({ state: "hidden" });
    await page.getByRole("button", { name: "退出专注", exact: true }).waitFor();

    assert.deepEqual(errors, []);
  } finally {
    await context.close();
  }
});
