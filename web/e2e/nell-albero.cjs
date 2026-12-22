// Prova nel browser di «Nell'albero» nei dettagli (6 dicembre 2026): con lo spazio chiuso, o
// con il genitore chiuso, il pulsante riapre lo spazio e i genitori e seleziona l'elemento.
// Uso: node web/e2e/nell-albero.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'nell-albero-data'); const PORT = 48011;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't'], { stdio: 'ignore' });
  await sleep(1000);
  const browser = await chromium.launch();
  const page = await (await browser.newContext({ viewport: { width: 1300, height: 800 } })).newPage();
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const row = (title) => page.locator('.tree .row', { has: page.locator(`.title:text-is("${title}")`) }).first();
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'Romanzo'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const space = page.url().split('/s/')[1].split(/[?#]/)[0];
    // Un capitolo, e una scena dentro.
    const sr = page.locator('.space-row').first(); await sr.hover(); await sr.locator('.add-child').click();
    await page.fill('#new-object-dialog input[name=title]', 'Capitolo primo'); await page.click('#new-object-dialog button[type=submit]');
    await row('Capitolo primo').waitFor();
    await row('Capitolo primo').hover(); await row('Capitolo primo').locator('.add-child').click();
    await page.fill('#new-object-dialog input[name=title]', 'La notte al bivacco'); await page.click('#new-object-dialog button[type=submit]');
    await page.waitForSelector('.tab.active .tab-title:text("La notte al bivacco")');
    await row('La notte al bivacco').waitFor();
    const id = await row('La notte al bivacco').getAttribute('data-open');

    // Il genitore chiuso: la scena non si vede.
    await row('Capitolo primo').locator('.twisty[data-toggle]').click();
    await page.waitForFunction((id) => !document.querySelector(`.tree .row[data-open="${id}"]`)?.offsetParent, id);
    await page.click('#details [data-action=reveal-tree]');
    await page.waitForSelector(`.tree .row.current[data-open="${id}"]`, { state: 'visible' });
    log('genitore chiuso: riaperto, scena selezionata');

    // Lo spazio chiuso, e la scheda «Tipi» al posto dell'albero.
    await page.click(`.space-row[data-toggle-space="${space}"] .space-name`);
    await page.waitForFunction((s) => document.querySelector(`.tree-root[data-space-tree="${s}"]`)?.hidden, space);
    await page.click('.view-tabs [data-view=types]');
    await page.click('#details [data-action=reveal-tree]');
    await page.waitForSelector(`.tree .row.current[data-open="${id}"]`, { state: 'visible' });
    assert.ok(!(await page.isHidden('section.view[data-view=tree]')), 'torna sull\'albero');
    log('spazio chiuso: riaperto, scena selezionata');
    await page.screenshot({ path: path.join(SP, 'nell-albero.png') });

    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error(e);
    await page.screenshot({ path: path.join(SP, 'nell-albero-errore.png') }).catch(() => {});
    process.exitCode = 1;
  } finally {
    await browser.close(); srv.kill();
  }
})();
