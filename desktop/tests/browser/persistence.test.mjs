import { before, after, test } from "node:test";
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";
import { chromium } from "playwright";

let server, browser, url;
before(async () => {
  server = await createServer({ root: fileURLToPath(new URL("../..", import.meta.url)), server: { host: "127.0.0.1", port: 0 } });
  await server.listen();
  url = server.resolvedUrls.local[0];
  browser = await chromium.launch({ channel: process.env.PLAYWRIGHT_CHANNEL || "chrome" });
});
after(async () => { await browser?.close(); await server?.close(); });

async function fixture(writable = true) {
  const context = await browser.newContext({ viewport: { width: 1000, height: 720 } });
  const page = await context.newPage();
  page.setDefaultTimeout(5000);
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.addInitScript(({ writable }) => {
    const text = Array.from({ length: 100 }, (_, i) => `第${i}段 甲😀乙。渡口的风吹来，一页页文字仍有自己的重量。`.repeat(3)).join("\n\n");
    const initial = { books: [{ id: "local:test", title: "测试手记", author: "本地", pinned: true, position: null }], settings: { font_size: 22, line_height: 1.8, text_width: 720, paragraph_gap: 12, night: false, preload_ahead: 3 }, writable };
    window.fixture = JSON.parse(localStorage.getItem("fixture") || "null") || initial;
    window.calls = [];
    window.fixture.books[0].bookmarks ??= [];
    window.failBookmarkWrites = false;
    window.failWrites = false;
    window.failFind = false;
    window.changedText = false;
    window.pauseFind = false;
    window.findJobs = [];
    window.pauseWrites = false;
    window.blockedWrites = [];
    window.releaseWrites = () => { window.pauseWrites = false; window.blockedWrites.splice(0).forEach((resolve) => resolve()); };
    window.destroyed = false;
    const callbacks = new Map(), listeners = new Map();
    let callbackId = 0;
    window.triggerClose = async () => {
      for (const [id, handler] of [...listeners]) await callbacks.get(handler)?.({ event: "tauri://close-requested", id, payload: null });
    };
    window.isTauri = true;
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: (_, id) => listeners.delete(id) };
    window.__TAURI_INTERNALS__ = {
      metadata: { currentWindow: { label: "main" } },
      transformCallback: (callback) => { callbacks.set(++callbackId, callback); return callbackId; },
      invoke: async (command, args) => {
        window.calls.push({ command, args });
        if (command === "plugin:event|listen") { listeners.set(args.handler, args.handler); return args.handler; }
        if (command === "plugin:event|unlisten") return;
        if (command === "plugin:window|destroy") { window.destroyed = true; return; }
        if (command === "local_shelf") return structuredClone(window.fixture);
        if (command === "cancel_local_find") return;
        if (command === "local_find") {
          if (window.failFind) throw new Error("fixture search failed");
          const query = args.query.trim(), hits = [];
          const currentText = window.changedText ? text.replaceAll("第20段", "第XX段") : text;
          for (let chapter = 0; chapter < 2; chapter++) {
            let cursor = 0;
            for (;;) {
              const start = currentText.indexOf(query, cursor);
              if (start < 0 || !query) break;
              hits.push({ chapter_id: `local-chapter:${chapter}`, chapter_title: chapter ? "第二章 渡口" : "第一章 起点", start: new TextEncoder().encode(currentText.slice(0, start)).length, end: new TextEncoder().encode(currentText.slice(0, start + query.length)).length, excerpt: query });
              cursor = start + query.length;
            }
          }
          const report = { total: 2, scanned: 2, truncated: hits.length > 200, hits: hits.slice(0, 200) };
          if (window.pauseFind) return new Promise((resolve) => window.findJobs.push(() => resolve(report)));
          return report;
        }
        if (command === "local_bookmarks") return structuredClone(window.fixture.books[0].bookmarks);
        if (command === "edit_local_bookmark") {
          if (window.failBookmarkWrites) throw new Error("fixture bookmark disk full");
          let marks = window.fixture.books[0].bookmarks;
          const same = (mark) => mark.item_id === args.position.item_id && JSON.stringify(mark.text_anchor) === JSON.stringify(args.position.text_anchor);
          if (args.remove) marks = marks.filter((mark) => !same(mark));
          else if (!marks.some(same)) marks.push(args.position);
          window.fixture.books[0].bookmarks = marks.slice(-200);
          localStorage.setItem("fixture", JSON.stringify(window.fixture));
          return structuredClone(window.fixture.books[0].bookmarks);
        }
        if (command === "local_chapter") {
          const position = window.fixture.books[0].position;
          const id = args.chapterId || position?.item_id || "local-chapter:0";
          return { book_id: "local:test", book_title: "测试手记", chapter_id: id, chapter_text: window.changedText ? text.replaceAll("第20段", "第XX段") : text, catalog: [{ id: "local-chapter:0", title: "第一章 起点" }, { id: "local-chapter:1", title: "第二章 渡口" }], position: position?.item_id === id ? position : null };
        }
        if (command.startsWith("save_")) {
          if (window.pauseWrites) await new Promise((resolve) => window.blockedWrites.push(resolve));
          if (window.failWrites) throw new Error("fixture disk full");
          if (command === "save_local_position") window.fixture.books[0].position = args.position;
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
  await page.getByRole("button", { name: "收藏", exact: true }).click();
  try { await page.getByRole("button", { name: /开始阅读|继续阅读/ }).click(); }
  catch (error) { console.error(await page.locator("body").innerText(), await page.evaluate(() => calls)); throw error; }
  await page.getByRole("heading", { name: /第一章 起点|第二章 渡口/ }).waitFor();
}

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
