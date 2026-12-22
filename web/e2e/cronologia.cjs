// Prova nel browser della cronologia: una modifica sostanziale crea una revisione, una
// versione salvata con un nome, confronto con il testo attuale, ripristino del solo testo dopo
// la conferma (il testo di prima resta nella cronologia), "Mostra gli autori".
// Uso: node web/e2e/cronologia.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'cronologia-data'); const PORT = 48031;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1400, height: 950 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  page.on('dialog', (d) => { errs.push(`dialogo del browser: ${d.message()}`); d.dismiss(); });
  const editor = () => page.locator('.pane.active .cs-editor');
  const saved = () => page.waitForFunction(() => /Salvato/.test(document.querySelector('.pane.active .status')?.textContent || ''), null, { timeout: 8000 }).catch(() => sleep(1500));
  const openHistory = async () => {
    await page.click('#details [data-action=history]');
    await page.waitForSelector('#history-dialog .history-now');
  };
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'Racconti'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const r = page.locator('.space-row').first(); await r.hover(); await r.locator('.add-child').click();
    await page.fill('#new-object-dialog input[name=title]', 'Il rifugio'); await page.click('#new-object-dialog button[type=submit]');
    await page.waitForSelector('.tab.active .tab-title:text("Il rifugio")');

    // Una modifica sostanziale (oltre 100 parole) crea una revisione automatica.
    await editor().click();
    await page.keyboard.type('Quando Anna entrò il fuoco era spento.');
    await page.keyboard.press('Enter');
    const long = Array.from({ length: 110 }, (_, i) => `parola${i}`).join(' ');
    await page.keyboard.insertText(long);
    await saved(); await sleep(400);
    await openHistory();
    await page.waitForSelector('#history-dialog .history-item-row .history-label:text("Modifiche")');
    log('modifica sostanziale: revisione automatica');

    // Una versione con nome.
    await page.click('#history-dialog .history-top button');
    await page.fill('#history-dialog input[name=name]', 'Prima stesura');
    await page.fill('#history-dialog input[name=note]', 'prima della revisione');
    await page.click('#history-dialog .history-version-form button[type=submit]');
    await page.waitForSelector('#history-dialog .history-named .history-label:text("★ Prima stesura")');
    await page.click('#history-dialog [aria-label=Chiudi]');
    log('versione con nome salvata');

    // Si cambia una parola e si confronta.
    await editor().locator('p').first().click();
    await page.keyboard.press('End');
    await page.keyboard.type(' Fuori nevicava.');
    await saved(); await sleep(400);
    await openHistory();
    await page.locator('#history-dialog .history-named').first().click();
    await page.waitForSelector('#history-dialog .history-diff ins:has-text("nevicava")');
    assert.ok(await page.isVisible('#history-dialog .history-equal'), 'i blocchi uguali sono riassunti');
    log('confronto con il testo attuale');

    // Si legge la versione, poi si ripristina con la conferma.
    await page.click('#history-dialog .history-tabs button:text("Leggi questa versione")');
    await page.waitForSelector('#history-dialog .history-text p:text("Quando Anna entrò il fuoco era spento.")');
    await page.click('#history-dialog [data-restore]');
    await page.waitForSelector('#history-dialog .history-confirm');
    await page.click('#history-dialog .history-confirm button:text("Ripristina")');
    await page.waitForSelector('#history-dialog .history-label:text("Prima di un ripristino")');
    await page.click('#history-dialog [aria-label=Chiudi]');
    await page.waitForFunction(() => !document.querySelector('.pane.active .cs-editor').textContent.includes('nevicava'), null, { timeout: 5000 });
    log('testo ripristinato; il testo di prima è nella cronologia');

    // Il ripristino si annulla ripristinando "Prima di un ripristino".
    await openHistory();
    await page.locator('#history-dialog .history-item-row', { hasText: 'Prima di un ripristino' }).click();
    await page.waitForSelector('#history-dialog .history-diff del:has-text("nevicava")');
    await page.click('#history-dialog [aria-label=Chiudi]');

    // Mostra gli autori.
    await page.click('.menus .menu-button:text("Vista")');
    await page.click('[data-action=toggle-authors]');
    await page.waitForSelector('.pane.active .cs-editor .cs-author');
    const title = await page.getAttribute('.pane.active .cs-editor .cs-author', 'title');
    assert.match(title, /^Tu · /);
    await page.click('.menus .menu-button:text("Vista")');
    await page.click('[data-action=toggle-authors]');
    await page.waitForFunction(() => !document.querySelector('.pane.active .cs-editor .cs-author'));
    log('colori per autore');

    // La cronologia non è nell'albero né nei file degli oggetti.
    const space = page.url().match(/\/s\/([\w-]+)/)[1];
    const objects = fs.readdirSync(path.join(DATA, 'spaces', space, 'objects'));
    assert.ok(objects.every((f) => f.endsWith('.json')) && objects.length === 1, String(objects));
    assert.ok(fs.existsSync(path.join(DATA, 'spaces', space, 'history')));
    assert.deepEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error(e);
    await page.screenshot({ path: path.join(SP, 'cronologia.png') }).catch(() => {});
    process.exitCode = 1;
  } finally {
    await browser.close(); srv.kill();
  }
})();
