// Steps that drive the real app through its UI. Shared by the UI end-to-end test and the
// screenshot script, so the screenshots show exactly what the test exercised.

export const PIN = "246810";

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export async function pressPin(page, digits) {
  for (const d of digits) await page.click(`[data-key="${d}"]`);
  await page.click('[data-key="enter"]');
}

export async function lampText(page) {
  return (await page.textContent('[data-test="vault-lamp"]'))?.trim() ?? "";
}

/** Creates the vault through the keypad (PIN, then the same PIN again). */
export async function createVault(page, pin = PIN) {
  await page.waitForSelector('[data-test="vault-lamp"]');
  await pressPin(page, pin);
  await page.waitForFunction(() => document.querySelector('[data-test="vault-lamp"]')?.textContent?.includes("REPEAT"));
  await pressPin(page, pin);
  await page.waitForSelector('[data-test="tab-servers"]', { timeout: 20000 });
}

export async function unlock(page, pin = PIN) {
  await page.waitForSelector('[data-test="vault-lamp"]');
  await pressPin(page, pin);
  await page.waitForSelector('[data-test="tab-servers"]', { timeout: 20000 });
}

export async function tab(page, name) {
  await page.click(`[data-test="tab-${name}"]`);
}

/** Makes a key in VAULT and returns its public key line. */
export async function makeKey(page, label) {
  await tab(page, "vault");
  await page.fill("#k-label", label);
  await page.click('[data-test="generate-key"]');
  const item = page.locator(`[data-key-label="${label}"]`);
  await item.waitFor();
  await item.locator('[data-test="show-pubkey"]').click();
  return (await item.locator('[data-test="pubkey"]').textContent()).trim();
}

export async function addServer(page, s) {
  await tab(page, "servers");
  await page.click('[data-test="add-server"]');
  await page.waitForSelector('[data-test="edit-screen"]');
  await page.fill("#f-name", s.name);
  await page.fill("#f-host", s.host);
  await page.fill("#f-port", String(s.port));
  await page.fill("#f-user", s.user);
  await page.fill("#f-agent", s.agentPort ? String(s.agentPort) : "");
  await page.fill("#f-logs", s.logs ?? "");
  await page.fill("#f-units", s.units ?? "");
  await page.click('[data-test="save-server"]');
  await page.waitForSelector('[data-test="server-detail"]');
}

export async function openServer(page, name) {
  await tab(page, "servers");
  await page.click(`.tile[data-server="${name}"]`);
  await page.waitForSelector('[data-test="server-detail"]');
}

/** Waits until `fn` (run in the page) returns a truthy value. */
export async function until(page, fn, arg, timeout = 15000) {
  return page.waitForFunction(fn, arg, { timeout, polling: 100 });
}

/** Lamp levels of a server tile, by lamp id. */
export async function tileLamps(page, name) {
  return page.$$eval(`.tile[data-server="${name}"] [data-lamp]`, (els) => Object.fromEntries(els.map((e) => [e.dataset.lamp, { level: e.dataset.level, text: e.textContent }])));
}

/** Drags the server list down from its top with the mouse, like a pull with a finger. */
export async function pullToRefresh(page) {
  const box = await page.locator('[data-test="server-list"]').boundingBox();
  const x = box.x + box.width / 2;
  const y = box.y + 10;
  await page.mouse.move(x, y);
  await page.mouse.down();
  for (let i = 1; i <= 12; i++) {
    await page.mouse.move(x, y + i * 18);
    await sleep(16);
  }
  const armed = await page.textContent('[data-test="pull"]');
  await page.mouse.up();
  return armed;
}

/** Every visible control smaller than `min` px in either direction. */
export async function smallTargets(page, min = 44) {
  return page.$$eval(
    "button, a[href], input, select, textarea, [role=button]",
    (els, min) =>
      els
        .filter((e) => {
          const r = e.getBoundingClientRect();
          const style = getComputedStyle(e);
          return r.width > 0 && r.height > 0 && style.visibility !== "hidden" && style.display !== "none";
        })
        .map((e) => {
          const r = e.getBoundingClientRect();
          return { what: `${e.tagName.toLowerCase()} "${(e.getAttribute("aria-label") || e.textContent || e.id || "").trim().slice(0, 30)}"`, w: Math.round(r.width), h: Math.round(r.height) };
        })
        .filter((t) => t.w < min || t.h < min),
    min,
  );
}

/** Whether anything sticks out sideways (no horizontal scrolling on a phone). */
export async function overflowX(page) {
  return page.evaluate(() => {
    const out = [];
    const width = document.documentElement.clientWidth;
    for (const el of document.querySelectorAll("body *")) {
      const r = el.getBoundingClientRect();
      if (r.width > 0 && r.right > width + 1) out.push(`${el.tagName.toLowerCase()}.${el.className}`.slice(0, 60));
    }
    return out.slice(0, 10);
  });
}

/** How far the page itself scrolls down (0 when only the main area scrolls, as it should). */
export async function overflowY(page) {
  return page.evaluate(() => Math.max(0, document.documentElement.scrollHeight - innerHeight));
}

/** Where the shell ends: the tab bar must sit on the bottom edge of the window. */
export async function shellFit(page) {
  return page.evaluate(() => {
    const tabs = document.querySelector("#tabs")?.getBoundingClientRect();
    return { h: innerHeight, app: Math.round(document.querySelector("#app").getBoundingClientRect().bottom), tabs: tabs ? Math.round(tabs.bottom) : null, doc: document.documentElement.scrollHeight };
  });
}
