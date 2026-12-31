const { chromium } = require("../target/ui10/node_modules/playwright-core"),
  assert = require("node:assert"),
  cp = require("node:child_process");
(async () => {
  const server = cp.spawn(
    process.argv[2] || "target/release/aether.exe",
    [
      "serve",
      "--port",
      "0",
      "--no-browser",
      "--base-url",
      "http://127.0.0.1:1",
    ],
    { windowsHide: true },
  );
  server.stderr.pipe(process.stderr);
  let browser;
  try {
    const url = await new Promise((resolve, reject) => {
      server.stdout.once("data", (v) => resolve(v.toString().split(" ")[1]));
      server.once("exit", () => reject(Error("early exit")));
    });
    browser = await chromium.launch({
      executablePath:
        "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
      headless: true,
    });
    let page = await browser.newPage({
        viewport: { width: 1366, height: 768 },
      }),
      errors = [];
    page.on("pageerror", (v) => {
      errors.push(v);
      console.log(v);
    });
    page.setDefaultTimeout(15000);
    await page.goto(url);
    let click = (k) => page.locator("#" + k).click(),
      nav = (k) => page.locator("nav button").filter({ hasText: k }).click(),
      wait = (k) => page.waitForSelector(k);
    await wait("#meters article");
    assert.equal(await page.locator("#ask").isDisabled(), true);
    assert.match(await page.locator("#recent").innerText(), /No requests/);
    await click("start");
    await click("run");
    await wait("#taskout pre");
    assert.equal(await page.locator("#taskout pre").first().innerText(), "10");
    await nav("Graph");
    await wait("#nodes button");
    assert.equal(await page.locator("#nodes button").count(), 3);
    await nav("Playground");
    await page.selectOption("#mode", "plan");
    await page.selectOption("#examples", { index: 2 });
    await click("run");
    await page.waitForSelector("#nodes button:nth-child(5)", {
      state: "attached",
    });
    await nav("Graph");
    await clickNode();
    async function clickNode() {
      await page.locator("#nodes button").nth(4).click();
      assert.match(await page.locator("#node").innerText(), /2, 3/);
    }
    await nav("Retrieval");
    await click("inspect");
    await wait("#evidence article");
    console.log((await page.locator("#evidence").innerText()).slice(0, 360));
    assert.match(await page.locator("#evidence").innerText(), /310/);
    assert.match(await page.locator("#evidence").innerText(), /#1/);
    await nav("Verification");
    await click("verify");
    await wait("#findings article");
    console.log(await page.locator("#findings").innerText());
    await page.fill("#claim", "{");
    await click("verify");
    assert.ok(await page.locator("#notice").innerText());
    await page.fill(
      "#claim",
      JSON.stringify({
        question: "Which port does Aria T0 use?",
        answer: "<img src=x onerror=alert(1)>",
        evidence: [{ label: "[S1]", text: "Aria T0 uses port 310." }],
      }),
    );
    await click("verify");
    await wait("#findings article");
    assert.equal(await page.locator("#findings img").count(), 0);
    assert.match(await page.locator("#findings").textContent(), /onerror/);
    await nav("Benchmarks");
    await click("audit");
    await wait("#report progress");
    await page.screenshot({ path: "target/ui10/study.png" });
    const download = page.waitForEvent("download");
    await click("export");
    const file = await download;
    assert.equal(
      JSON.parse(require("fs").readFileSync(await file.path(), "utf8")).audit
        .records,
      172,
    );
    await page.selectOption("#report select:first-of-type", "retrieval");
    assert.match(await page.locator("#report").innerText(), /MRR@10/);
    await nav("Overview");
    await page.waitForTimeout(5100);
    await page.screenshot({ path: "target/ui10/home.png" });
    await click("theme");
    for (const width of [390, 768, 1366]) {
      await page.setViewportSize({ width, height: 768 });
      assert(
        await page.evaluate(
          () => document.documentElement.scrollWidth <= innerWidth,
        ),
      );
      if (width === 390)
        await page.screenshot({ path: "target/ui10/mobile.png" });
    }
    assert.deepEqual(errors, []);
    console.log("browser ok");
  } catch (e) {
    console.error(e);
    process.exitCode = 1;
  } finally {
    await browser?.close();
    server.kill();
  }
})();
