// Prova nel browser dei segnali di attesa: le risposte del server sono rallentate apposta.
// - importazione: durante caricamento e analisi c'è l'icona, i pulsanti di scelta e "Importa"
//   sono disattivati; "Importa" si attiva a fine analisi; durante la scrittura compare la
//   finestra di attesa sopra il dialogo;
// - sposta nel cestino ed elimina spazio: finestra di attesa, che sparisce alla fine;
// - un'operazione breve non fa comparire nulla.
// Uso: node web/e2e/attesa.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'attesa-data'); const PORT = 48007;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  const src = path.join(SP, 'attesa-src', 'Racconti');
  fs.rmSync(path.dirname(src), { recursive: true, force: true });
  fs.mkdirSync(path.join(src, 'Cartella'), { recursive: true });
  for (let i = 1; i <= 3; i++) fs.writeFileSync(path.join(src, 'Cartella', `Testo ${i}.md`), `# Testo ${i}\n\nCiao.\n`);
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1300, height: 850 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  // Risposte lente per le operazioni da provare.
  const slow = (re, ms) => page.route(re, async (route) => { await sleep(ms); await route.continue(); });
  const busyOpen = () => page.evaluate(() => !!document.querySelector('.busy-dialog[open]'));
  const space = (name) => (name === 'Cestino' ? page.locator('li.space-trash') : page.locator('li.space', { has: page.locator(`.space-name:text-is("${name}")`) }));
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'Esistente'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);

    await slow(/\/api\/import\/uploads\/[^/]+\/analyze$/, 1500);
    await slow(/\/api\/import\/[0-9a-f-]{36}$/, 1500);
    await page.click('.menu-button:text("File")'); await page.click('.menu-items [data-action="import"]');
    const submit = page.locator('#import-dialog button[type=submit]');
    assert.ok(await submit.isDisabled(), 'Importa disattivato prima di scegliere');
    await page.setInputFiles('#import-dialog input[name=folder]', src);
    await page.waitForSelector('#import-dialog .import-status .spinner');
    const status = await page.textContent('#import-dialog .import-status');
    log('stato:', status);
    assert.ok(/Analisi|Caricamento|Lettura/.test(status));
    assert.ok(await submit.isDisabled(), 'Importa disattivato durante l\'analisi');
    assert.ok(await page.locator('#import-dialog input[name=folder]').isDisabled());
    assert.strictEqual(await page.$eval('#import-dialog form', (f) => f.getAttribute('aria-busy')), 'true');
    await page.waitForSelector('#import-dialog .import-plan:not([hidden])');
    assert.ok(await submit.isEnabled(), 'Importa attivo dopo l\'analisi');
    assert.strictEqual(await page.locator('#import-dialog .import-status .spinner').count(), 0);

    await submit.click();
    await page.waitForSelector('.busy-dialog[open]');
    log('attesa:', await page.textContent('.busy-dialog .busy-text'));
    assert.ok((await page.textContent('.busy-dialog .busy-text')).includes('Importazione di 4 elementi'));
    // La finestra di attesa è sopra il dialogo e blocca i clic sotto.
    assert.ok(await submit.isDisabled());
    await page.waitForSelector('.toast:has-text("Importati")');
    assert.ok(!(await busyOpen()));
    assert.ok(!(await page.isVisible('#import-dialog')));

    // Sposta nel cestino, lento: finestra di attesa.
    const row = space('Racconti').locator('.tree .row', { has: page.locator('.title:text-is("Cartella")') }).first();
    await row.waitFor();
    await slow(/\/trash$/, 1200);
    await row.hover(); await row.locator('[data-row-menu]').click();
    await page.click('.row-popup button:text-is("Sposta nel cestino")');
    await page.waitForSelector('.busy-dialog[open]');
    log('attesa:', await page.textContent('.busy-dialog .busy-text'));
    assert.ok((await page.textContent('.busy-dialog .busy-text')).includes('Spostamento di «Cartella» nel cestino'));
    await page.waitForSelector('.toast:has-text("spostato nel cestino")');
    assert.ok(!(await busyOpen()));
    await page.unroute(/\/trash$/);

    // Elimina spazio, veloce: nessuna finestra (sotto i 300 ms non compare).
    let seen = false;
    await page.exposeFunction('busySeen', () => { seen = true; });
    await page.evaluate(() => new MutationObserver(() => { if (document.querySelector('.busy-dialog[open]')) window.busySeen(); })
      .observe(document.body, { subtree: true, attributes: true, attributeFilter: ['open'] }));
    const r = space('Racconti').locator('.space-row'); await r.hover(); await r.locator('[data-row-menu]').click();
    await page.click('.row-popup button:text-is("Elimina spazio…")');
    await page.click('.confirm-dialog button[value=yes]');
    await page.waitForSelector('.toast:has-text("Spazio «Racconti» eliminato")');
    log('finestra per un\'operazione breve:', seen);
    assert.ok(!seen);
    assert.ok(!(await page.evaluate(() => document.body.classList.contains('is-busy'))));

    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error('ERRORE', e.message, errs); process.exitCode = 1;
    await page.screenshot({ path: path.join(SP, 'attesa.png') });
  } finally { await browser.close(); srv.kill(); }
})();
