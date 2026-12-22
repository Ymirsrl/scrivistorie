// Prova nel browser dello spegnimento dal menu Scrivistorie: Annulla non spegne; Spegni salva
// il testo in sospeso, la pagina dice che è spento, il processo del server esce da solo
// (con una scheda aperta, quindi con la WebSocket collegata). Poi lo stesso dalla pagina iniziale.
// Uso: node web/e2e/spegni.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'spegni-data'); const PORT = 48015;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);
const start = () => {
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't'], { stdio: 'ignore' });
  srv.exited = new Promise((r) => srv.on('exit', (code) => r(code)));
  return sleep(1000).then(() => srv);
};
const exitedWithin = (srv, ms) => Promise.race([srv.exited.then((c) => ({ code: c })), sleep(ms).then(() => null)]);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  let srv = await start();
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1300, height: 800 } });
  const errs = []; page.on('pageerror', (e) => { errs.push(e.message); console.log(e.stack); });
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'S'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const r = page.locator('.space-row').first(); await r.hover(); await r.locator('.add-child').click();
    await page.fill('#new-object-dialog input[name=title]', 'Ultima pagina'); await page.click('#new-object-dialog button[type=submit]');
    await page.waitForSelector('.tab.active .tab-title:text("Ultima pagina")');

    log('menu Scrivistorie');
    await page.click('.menu-brand .menu-button');
    assert.deepStrictEqual((await page.locator('.menu-brand .menu-items > *:not(hr)').allTextContents()).map((t) => t.trim()),
      ['Pagina iniziale (tutti gli spazi)', 'Cartelle di lavoro…', 'Tipi e campi…', 'Sincronizzazione…', 'Cerca il server', 'Portachiavi…', 'Blocca gli spazi cifrati', 'Spegni Scrivistorie…']);
    await page.click('.menu-brand [data-action="shutdown"]');
    await page.click('.confirm-dialog button[value=no]');
    assert.strictEqual(await exitedWithin(srv, 800), null, 'Annulla non spegne');

    log('testo non ancora salvato, poi Spegni subito');
    await page.locator('.pane.active .cs-editor').click(); await page.keyboard.type('Le ultime parole prima di spegnere.');
    await page.click('.menu-brand .menu-button'); await page.click('.menu-brand [data-action="shutdown"]');
    await page.click('.confirm-dialog button[value=yes]');
    await page.waitForSelector('.shutdown-page');
    const res = await exitedWithin(srv, 5000);
    log('uscita del server:', res);
    assert.ok(res && res.code === 0, 'il processo esce da solo, con codice 0');
    const dir = path.join(DATA, 'spaces', fs.readdirSync(path.join(DATA, 'spaces')).find((d) => fs.readFileSync(path.join(DATA, 'spaces', d, 'space.json'), 'utf8').includes('"name": "S"')), 'objects');
    const texts = fs.readdirSync(dir).map((f) => JSON.stringify(JSON.parse(fs.readFileSync(path.join(dir, f))).body));
    assert.ok(texts.some((t) => t.includes('Le ultime parole prima di spegnere.')), 'il testo in sospeso è stato salvato');
    await sleep(1500);
    assert.ok(await page.isVisible('.shutdown-page'), 'la pagina resta sul messaggio, senza tentativi di riconnessione visibili');

    log('dalla pagina iniziale');
    srv = await start();
    await page.goto(`http://127.0.0.1:${PORT}/`);
    await page.click('.home-shutdown [data-action="shutdown"]');
    await page.click('.confirm-dialog button[value=yes]');
    await page.waitForSelector('.shutdown-page');
    const res2 = await exitedWithin(srv, 5000);
    assert.ok(res2 && res2.code === 0);

    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error('ERRORE', e.message, errs); process.exitCode = 1;
    await page.screenshot({ path: path.join(SP, 'spegni.png') });
  } finally { await browser.close(); srv.kill(); }
})();
