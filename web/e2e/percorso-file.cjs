// Prova nel browser di "Mostra nella cartella" e "Copia il percorso del file" nel menu ⋮.
// Il gestore dei file è finto: `dbus-send` e `xdg-open` sono script che annotano gli argomenti.
// Uso: node web/e2e/percorso-file.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'percorso-file-data'); const PORT = 48009;
const FAKE = path.join(SP, 'percorso-file-bin'); const CALLS = path.join(SP, 'percorso-file-calls.txt');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true }); fs.rmSync(FAKE, { recursive: true, force: true }); fs.rmSync(CALLS, { force: true });
  fs.mkdirSync(FAKE, { recursive: true });
  // dbus-send riesce (il file viene selezionato); xdg-open annota la cartella.
  for (const cmd of ['dbus-send', 'xdg-open']) {
    fs.writeFileSync(path.join(FAKE, cmd), `#!/bin/sh\necho "${cmd} $*" >> '${CALLS}'\n${cmd === 'dbus-send' ? 'exit "${FAKE_DBUS_EXIT:-0}"' : ''}\n`, { mode: 0o755 });
  }
  const calls = () => (fs.existsSync(CALLS) ? fs.readFileSync(CALLS, 'utf8').trim().split('\n') : []);
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't'], {
    stdio: 'ignore', env: { ...process.env, PATH: `${FAKE}:${process.env.PATH}` },
  });
  await sleep(1000);
  const browser = await chromium.launch();
  const context = await browser.newContext({ viewport: { width: 1300, height: 800 } });
  await context.grantPermissions(['clipboard-read', 'clipboard-write'], { origin: `http://127.0.0.1:${PORT}` });
  const page = await context.newPage();
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const menu = async (row, item) => { await row.hover(); await row.locator('[data-row-menu]').click(); await page.click(`.row-popup button:text-is("${item}")`); };
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'Città e storie'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const space = page.url().split('/s/')[1].split(/[?#]/)[0];
    const r = page.locator('.space-row').first(); await r.hover(); await r.locator('.add-child').click();
    await page.fill('#new-object-dialog input[name=title]', 'Il motociclista'); await page.click('#new-object-dialog button[type=submit]');
    const row = page.locator('.tree .row', { has: page.locator('.title:text-is("Il motociclista")') }).first();
    await row.waitFor();
    const id = await row.getAttribute('data-open');
    const file = fs.realpathSync(path.join(DATA, 'spaces', space, 'objects', `${id}.json`));

    // Nei dettagli l'id sta dopo gli altri campi, subito prima degli alias, e si copia col pulsante.
    await page.waitForSelector('#details .field-id code');
    const labels = await page.$$eval('#details .details-body section:first-of-type .field', (fs) => fs.map((f) => (f.querySelector('label, .field-label') || {}).textContent));
    log('proprietà:', labels.join(' | '));
    assert.deepStrictEqual(labels.slice(0, 6), ['Tipo', 'Titolo', 'Autore', 'Quando', 'Lingua', 'ID']);
    assert.strictEqual(await page.textContent('#details .field-id code'), id);
    await page.click('#details .id-copy');
    await page.waitForFunction(async (id) => (await navigator.clipboard.readText()) === id, id);
    await page.screenshot({ path: path.join(SP, 'id-dettagli.png'), clip: { x: 990, y: 40, width: 310, height: 220 } });

    // Il menu ha le voci nuove, con i separatori tra i gruppi.
    await row.hover(); await row.locator('[data-row-menu]').click();
    const items = await page.locator('.row-popup button').allTextContents();
    log('menu:', items.join(' | '));
    assert.deepStrictEqual(items, ['Rinomina', 'Duplica', 'Dividi…', 'Copia', 'Grafo', 'Linea del tempo', 'Cronologia e versioni…', 'Salva una versione…', 'Elimina la cronologia…', 'Condividi…', 'Mostra nella cartella', 'Copia il percorso del file', 'Sposta in un altro spazio…', 'Sposta nel cestino']);
    // Separatori tra i gruppi: copia, grafo, cronologia, condivisione e file, voce distruttiva.
    assert.strictEqual(await page.locator('.row-popup hr').count(), 4);
    await page.keyboard.press('Escape');

    await menu(row, 'Copia il percorso del file');
    await page.waitForSelector('.toast:has-text("Percorso copiato")');
    const copied = await page.evaluate(() => navigator.clipboard.readText());
    log('appunti:', copied);
    assert.strictEqual(copied, file);

    await menu(row, 'Mostra nella cartella');
    await sleep(800);
    log('chiamate:', calls());
    assert.strictEqual(calls().length, 1);
    assert.ok(calls()[0].startsWith('dbus-send ') && calls()[0].includes('org.freedesktop.FileManager1.ShowItems'));
    assert.ok(calls()[0].includes(`array:string:file://${file.replace(/ /g, '%20')}`), calls()[0]);
    assert.strictEqual(await page.locator('.toast-error').count(), 0);

    // Lo spazio: cartella aperta con xdg-open, percorso della cartella copiato.
    const sr = page.locator('.space-row').first();
    await sr.hover(); await sr.locator('[data-row-menu]').click();
    assert.deepStrictEqual(await page.locator('.row-popup button').allTextContents(),
      ['Rinomina', 'Grafo dello spazio', 'Linea del tempo', 'Condividi…', 'Mostra nella cartella', 'Copia il percorso della cartella', 'Esporta lo spazio (non cifrato)…', 'Importa un pacchetto Scrivistorie…', 'Cifra lo spazio…', 'Elimina spazio…']);
    await page.click('.row-popup button:text-is("Mostra nella cartella")');
    await sleep(800);
    assert.strictEqual(calls()[1], `xdg-open ${fs.realpathSync(path.join(DATA, 'spaces', space))}`);
    await menu(sr, 'Copia il percorso della cartella');
    await page.waitForFunction(async (dir) => (await navigator.clipboard.readText()) === dir, fs.realpathSync(path.join(DATA, 'spaces', space)));

    // Nel cestino le voci restano e puntano al file nella cartella del cestino.
    await menu(row, 'Sposta nel cestino');
    await page.locator('li.space-trash .space-row').click();
    const trow = page.locator('li.space-trash .tree .row', { has: page.locator('.title:text-is("Il motociclista")') }).first();
    await trow.waitFor();
    await menu(trow, 'Copia il percorso del file');
    // Il messaggio della copia precedente può essere ancora a schermo: si aspetta il nuovo percorso.
    await page.waitForFunction(async (id) => (await navigator.clipboard.readText()).endsWith(`${id}.json`), id);
    const moved = await page.evaluate(() => navigator.clipboard.readText());
    log('nel cestino:', moved);
    assert.ok(moved !== file && moved.endsWith(`${id}.json`) && fs.existsSync(moved));

    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error('ERRORE', e.message, errs); process.exitCode = 1;
    await page.screenshot({ path: path.join(SP, 'percorso-file.png') });
  } finally { await browser.close(); srv.kill(); }
})();
