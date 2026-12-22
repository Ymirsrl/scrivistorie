// Prova nel browser del tema (pulsante rapido, menu Vista, scelta ricordata) e del cambio di
// tipo dal pannello dettagli (tipo proposto e "Altro…"), con albero e file aggiornati.
// Uso: node web/e2e/tema-tipo.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'tema-tipo-data'); const PORT = 47993;
// La cartella dello spazio creato dalla prova (non quella del cestino).
const userSpace = (data) => require('fs').readdirSync(require('path').join(data, 'spaces'))
  .find((d) => !/"kind": "trash"/.test(require('fs').readFileSync(require('path').join(data, 'spaces', d, 'space.json'), 'utf8')));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1300, height: 800 }, colorScheme: 'light' });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const bg = () => page.evaluate(() => getComputedStyle(document.body).backgroundColor);
  const theme = () => page.evaluate(() => document.documentElement.dataset.theme || 'auto');
  const typeOnDisk = () => {
    const dir = path.join(DATA, 'spaces', userSpace(DATA), 'objects');
    return JSON.parse(fs.readFileSync(path.join(dir, fs.readdirSync(dir)[0]))).type;
  };
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    // Il pulsante c'è anche nella pagina degli spazi.
    const light = await bg();
    await page.click('[data-theme-toggle]');
    assert.strictEqual(await theme(), 'dark'); const darkBg = await bg();
    assert.notStrictEqual(darkBg, light);
    log('sfondo chiaro', light, '— scuro', darkBg);

    await page.fill('#space-name', 'S'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    assert.strictEqual(await theme(), 'dark', 'la scelta vale anche nelle altre pagine');
    await page.reload(); assert.strictEqual(await bg(), darkBg, 'la scelta resta dopo il ricaricamento');

    // Menu Vista: chiaro, poi automatico (sistema chiaro → chiaro, sistema scuro → scuro).
    const vista = async (t) => { await page.click('.menu-button:text("Vista")'); await page.click(`[data-theme-set="${t}"]`); };
    await vista('light'); assert.strictEqual(await theme(), 'light'); assert.strictEqual(await bg(), light);
    await vista('auto'); assert.strictEqual(await theme(), 'auto'); assert.strictEqual(await bg(), light);
    await page.emulateMedia({ colorScheme: 'dark' }); assert.strictEqual(await bg(), darkBg);
    await page.click('.menu-button:text("Vista")');
    assert.strictEqual(await page.getAttribute('[data-theme-set="auto"]', 'aria-checked'), 'true');
    await page.keyboard.press('Escape'); await page.click('.columns', { position: { x: 600, y: 400 } }).catch(() => {});
    await page.screenshot({ path: path.join(SP, 'tema-scuro.png') });

    // Cambio di tipo.
    const r = page.locator('.space-row').first(); await r.hover(); await r.locator('.add-child').click();
    await page.selectOption('#new-object-dialog select[name=type]', 'progetto');
    await page.fill('#new-object-dialog input[name=title]', 'Neve'); await page.click('#new-object-dialog button[type=submit]');
    await page.waitForSelector('#details .type-select');
    await page.locator('.pane.active .cs-editor').click(); await page.keyboard.type('Il testo resta.'); await sleep(1200);
    await page.selectOption('#details .type-select', 'libro');
    await page.waitForSelector('#details .type-badge:text("Libro")');
    await page.waitForSelector('.tree .row:has(.title:text-is("Neve")) :text("libro")');
    assert.strictEqual(typeOnDisk(), 'libro');
    log('tipo cambiato in', typeOnDisk());

    await page.selectOption('#details .type-select', '');
    assert.ok(await page.isVisible('#details .custom-type-input'));
    await page.fill('#details .custom-type-input', 'saga'); await page.keyboard.press('Enter');
    await page.waitForSelector('#details .type-badge:text("saga")');
    assert.strictEqual(typeOnDisk(), 'saga');
    assert.strictEqual(await page.inputValue('#details .type-select'), 'saga');
    assert.strictEqual((await page.locator('.pane.active .cs-editor').textContent()).trim(), 'Il testo resta.');
    await page.waitForSelector('.tree .row:has(.title:text-is("Neve")) :text("saga")', { timeout: 4000 });
    log('tipo libero:', typeOnDisk());
    await page.screenshot({ path: path.join(SP, 'tipo.png') });

    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error('ERRORE', e.message, errs); process.exitCode = 1;
    await page.screenshot({ path: path.join(SP, 'tema-tipo.png') });
  } finally { await browser.close(); srv.kill(); }
})();
