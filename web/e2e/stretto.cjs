// Prova nel browser degli schermi stretti (telefoni, docs/mobile.md): la pagina non è più larga
// dello schermo, le colonne laterali sono cassetti, aprire un elemento li chiude, la ricerca li
// apre. Uso: node web/e2e/stretto.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'stretto-data'); const PORT = 47871;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 412, height: 840 }, isMobile: true, hasTouch: true });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const larga = () => page.evaluate(() => [document.documentElement.scrollWidth, window.innerWidth]);
  const sta = async (che) => { const [w, i] = await larga(); assert.ok(w <= 412 && i <= 412, `${che}: pagina larga ${w}, finestra ${i}`); };
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'S'); await page.tap('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    await page.waitForSelector('.space-row', { state: 'attached' });
    await sta('spazio');
    assert.ok(!(await page.isVisible('#left')) && !(await page.isVisible('#details')));

    await page.tap('.drawer-button[data-action=toggle-left]');
    await page.waitForSelector('.space-row .add-child', { state: 'visible' });
    log('cassetto a sinistra, con il + senza passare sopra');
    await page.tap('.space-row .add-child');
    await page.fill('#new-object-dialog input[name=title]', 'Neve'); await page.tap('#new-object-dialog button[type=submit]');
    await page.waitForSelector('.cs-editor');
    await page.waitForSelector('.tree .row[data-open]', { state: 'attached' });
    await sta('documento');

    if (!(await page.isVisible('#left'))) await page.tap('.drawer-button[data-action=toggle-left]');
    await page.tap('.tree .row[data-open]');
    await page.waitForSelector('#left', { state: 'hidden' });
    log('aprire un elemento chiude il cassetto');

    await page.tap('.drawer-button[data-action=toggle-right]'); await page.waitForSelector('#details', { state: 'visible' });
    await page.tap('.drawer-button[data-action=toggle-left]'); await page.waitForSelector('#left', { state: 'visible' });
    assert.ok(!(await page.isVisible('#details')), 'un cassetto per volta');
    await page.touchscreen.tap(405, 600); await page.waitForSelector('#left', { state: 'hidden' });
    log('toccare il testo chiude il cassetto');

    await page.tap('.search-box'); await page.waitForSelector('#search-input', { state: 'visible' });
    log('la ricerca apre il cassetto');

    // Su uno schermo largo tutto come prima.
    await page.setViewportSize({ width: 1400, height: 800 });
    assert.ok((await page.isVisible('#left')) && (await page.isVisible('#details')));
    assert.ok(!(await page.isVisible('.drawer-button')));
    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error('ERRORE', e.message, errs); process.exitCode = 1;
    await page.screenshot({ path: path.join(SP, 'stretto.png') });
  } finally { await browser.close(); srv.kill(); }
})();
