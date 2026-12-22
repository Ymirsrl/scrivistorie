// Prova nel browser dello spostamento tra spazi: dal menu ⋮ («Sposta in un altro spazio…»)
// e trascinando la riga sulla riga di un altro spazio. L'elemento va con i figli; la scheda
// aperta si riapre nello spazio nuovo.
// Uso: node web/e2e/sposta-spazi.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const { randomUUID } = require('crypto');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'sposta-data'); const PORT = 48101;
const SHOTS = path.join(SP, 'sposta-shots');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);
const par = (text) => ({ id: randomUUID(), type: 'paragraph', content: [{ text }] });

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  fs.mkdirSync(SHOTS, { recursive: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  try {
    const newSpace = async (name) => {
      await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
      await page.fill('#space-name', name); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
      return page.url().split('/s/')[1];
    };
    const b = await newSpace('Il bivacco');
    const a = await newSpace('Il rifugio');
    const create = (space, title, parent, body) => page.evaluate(async ([space, title, parent, body]) => {
      const r = await fetch(`/api/spaces/${space}/objects`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'capitolo', parent, fields: { titolo: title }, body }) });
      if (!r.ok) throw new Error(await r.text());
      return (await r.json()).object.id;
    }, [space, title, parent, body]);
    const cap = await create(a, 'La frana', null, [par('Il ghiaione si mosse di notte.')]);
    await create(a, 'Sotto i sassi', cap, [par('Una scena.')]);
    await page.reload();
    const row = (space, title) => page.locator(`li.space[data-space-node="${space}"] .row:has(.title:text-is("${title}"))`);
    await row(a, 'La frana').click();
    await page.waitForSelector('.pane.active .cs-editor:has-text("ghiaione")');

    // 1. Dal menu ⋮.
    await row(a, 'La frana').hover();
    await row(a, 'La frana').locator('[data-row-menu]').click();
    await page.click('.row-popup button:text-is("Sposta in un altro spazio…")');
    await page.waitForSelector('.move-dialog[open]');
    await page.screenshot({ path: path.join(SHOTS, '1-dialogo.png') });
    await page.check(`.move-dialog input[value="${b}"]`);
    await page.click('.move-dialog button[type=submit]');
    await row(b, 'La frana').waitFor({ timeout: 10000 });
    await row(a, 'La frana').waitFor({ state: 'detached', timeout: 10000 });
    // La scheda si riapre nello spazio nuovo.
    await page.waitForSelector('.tab.active .tab-title:text("La frana")', { timeout: 10000 });
    await page.waitForSelector('.pane.active .cs-editor:has-text("ghiaione")');
    const ok = await page.evaluate(async ([b, cap]) => (await fetch(`/api/spaces/${b}/objects/${cap}`)).ok, [b, cap]);
    assert.ok(ok, 'l\'oggetto è nel bivacco');
    const kids = await page.evaluate(async ([b, cap]) => (await (await fetch(`/api/spaces/${b}/tree?parent=${cap}`)).json()).map((n) => n.title), [b, cap]);
    assert.deepStrictEqual(kids, ['Sotto i sassi']);
    await page.screenshot({ path: path.join(SHOTS, '2-spostato.png') });
    log('dal menu: spostato con il figlio, scheda riaperta');

    // 2. Trascinando la riga sulla riga del rifugio: torna lì.
    const src = await row(b, 'La frana').boundingBox();
    const dst = await page.locator(`li.space[data-space-node="${a}"] .space-row`).boundingBox();
    await page.mouse.move(src.x + 30, src.y + src.height / 2);
    await page.mouse.down();
    await page.mouse.move(src.x + 40, src.y + src.height / 2 + 10, { steps: 4 });
    await page.mouse.move(dst.x + 40, dst.y + dst.height / 2, { steps: 10 });
    await page.mouse.up();
    await row(a, 'La frana').waitFor({ timeout: 10000 });
    await row(b, 'La frana').waitFor({ state: 'detached', timeout: 10000 });
    log('trascinato sulla riga di un altro spazio: spostato');
    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    await page.screenshot({ path: path.join(SHOTS, 'errore.png') }).catch(() => {});
    console.log('ERRORE', e.message, errs);
    process.exitCode = 1;
  } finally {
    await browser.close(); srv.kill();
  }
})();
