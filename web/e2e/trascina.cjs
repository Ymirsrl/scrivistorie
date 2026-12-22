// Prova nel browser dello spostamento con il trascinamento: un capitolo trascinato nella
// «Struttura» dei dettagli si sposta nel testo con tutto il suo contenuto; un paragrafo si
// sposta con la maniglia ⠿ a sinistra. I blocchi tengono i loro id (e i commenti), l'ordine
// nuovo si salva.
// Uso: node web/e2e/trascina.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'trascina-data'); const PORT = 48081;
const SHOTS = path.join(SP, 'trascina-shots');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  fs.mkdirSync(SHOTS, { recursive: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  // (Il paragrafo vuoto da cui si è partiti resta in fondo: non conta.)
  const blocks = () => page.$$eval('.pane.active .cs-editor > *', (bs) => bs.map((b) => [b.tagName.toLowerCase(), b.textContent, b.dataset.id]).filter(([, t]) => t !== ''));
  const texts = async () => (await blocks()).map(([, t]) => t);
  const outline = () => page.$$eval('#details .outline li', (ls) => ls.map((l) => l.textContent.trim()));
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'Racconti'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const r = page.locator('.space-row').first(); await r.hover(); await r.locator('.add-child').click();
    await page.fill('#new-object-dialog input[name=title]', 'Il romanzo'); await page.click('#new-object-dialog button[type=submit]');
    await page.waitForSelector('.tab.active .tab-title:text("Il romanzo")');
    await page.locator('.pane.active .cs-editor').click();
    const parts = [['Primo', 'Testo uno.'], ['Secondo', 'Testo due.'], ['Terzo', 'Testo tre.']];
    for (const [i, [h, p]] of parts.entries()) {
      await page.keyboard.type(`## ${h}`); await page.keyboard.press('Enter');
      await page.keyboard.type(p);
      if (i < parts.length - 1) await page.keyboard.press('Enter');
    }
    await page.waitForFunction(() => document.querySelectorAll('#details .outline li').length === 3, null, { timeout: 15000 });
    const before = new Map((await blocks()).map(([, t, id]) => [t, id]));
    assert.deepStrictEqual(await texts(), ['Primo', 'Testo uno.', 'Secondo', 'Testo due.', 'Terzo', 'Testo tre.']);

    // 1. «Terzo» trascinato sulla metà alta di «Primo» nella Struttura.
    const li = (t) => page.locator('#details .outline li', { hasText: t });
    await li('Terzo').dragTo(li('Primo'), { targetPosition: { x: 20, y: 2 } });
    await page.waitForFunction(() => document.querySelector('.pane.active .cs-editor > *').textContent === 'Terzo');
    assert.deepStrictEqual(await texts(), ['Terzo', 'Testo tre.', 'Primo', 'Testo uno.', 'Secondo', 'Testo due.']);
    assert.deepStrictEqual(await outline(), ['Terzo', 'Primo', 'Secondo']);
    for (const [, t, id] of await blocks()) assert.strictEqual(id, before.get(t), `id cambiato: ${t}`);
    await page.screenshot({ path: path.join(SHOTS, '1-struttura.png') });
    log('capitolo spostato dalla Struttura, con il suo testo e gli stessi id');
    // Dentro sé stesso: niente. Sotto l'ultimo: in fondo.
    await li('Primo').dragTo(li('Secondo'), { targetPosition: { x: 20, y: 18 } });
    await page.waitForFunction(() => [...document.querySelectorAll('.pane.active .cs-editor > *')].filter((b) => b.textContent).pop().textContent === 'Testo uno.');
    assert.deepStrictEqual(await texts(), ['Terzo', 'Testo tre.', 'Secondo', 'Testo due.', 'Primo', 'Testo uno.']);

    // 2. La maniglia: «Testo due.» in cima al testo.
    const due = page.locator('.pane.active .cs-editor > p', { hasText: 'Testo due.' });
    await due.hover();
    const handle = page.locator('.pane.active .cs-drag-handle');
    await handle.waitFor({ state: 'visible' });
    await page.screenshot({ path: path.join(SHOTS, '2-maniglia.png') });
    // (Con il mouse vero: la maniglia compare al passaggio sul blocco.)
    const first = page.locator('.pane.active .cs-editor > *').first();
    const hb = await handle.boundingBox(); const fb = await first.boundingBox();
    await page.mouse.move(hb.x + hb.width / 2, hb.y + hb.height / 2);
    await page.mouse.down();
    await page.mouse.move(fb.x + 30, fb.y + 4, { steps: 12 });
    await page.waitForSelector('.pane.active .cs-drop-line:not([hidden])');
    await page.screenshot({ path: path.join(SHOTS, '3-trascinamento.png') });
    await page.mouse.up();
    await page.waitForFunction(() => document.querySelector('.pane.active .cs-editor > *').textContent === 'Testo due.', null, { timeout: 5000 });
    assert.deepStrictEqual(await texts(), ['Testo due.', 'Terzo', 'Testo tre.', 'Secondo', 'Primo', 'Testo uno.']);
    for (const [, t, id] of await blocks()) assert.strictEqual(id, before.get(t), `id cambiato: ${t}`);
    log('paragrafo spostato con la maniglia, stesso id');

    // 3. Salvato: dopo il ricaricamento l'ordine resta.
    await page.waitForSelector('.status:text("salvato"), .pane.active .save-status:text("salvato")', { timeout: 10000 }).catch(() => sleep(2500));
    await sleep(1500);
    await page.reload();
    await page.waitForSelector('.pane.active .cs-editor:has-text("Testo due")');
    assert.deepStrictEqual(await texts(), ['Testo due.', 'Terzo', 'Testo tre.', 'Secondo', 'Primo', 'Testo uno.']);
    for (const [, t, id] of await blocks()) assert.strictEqual(id, before.get(t), `id cambiato dopo il salvataggio: ${t}`);
    log('ordine salvato');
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
