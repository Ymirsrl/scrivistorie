// Prova nel browser delle funzioni della finestra dell'app (docs/app.md), senza la finestra:
// la pagina riceve `window.__SCRIVISTORIE_APP__` come gliela darebbe la finestra, e il server
// salva «con nome» in una cartella di prova (SCRIVISTORIE_FINESTRA_PROVA) invece di chiedere.
// Esportazione e pacchetto salvati come file, «Mostra nella cartella», «Esci» senza domande,
// la chiusura della finestra che salva il testo in sospeso e spegne il server.
// Uso: node web/e2e/finestra.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const ROOT = path.join(SP, 'finestra'); const DATA = path.join(ROOT, 'dati'); const SALVATI = path.join(ROOT, 'salvati');
const PORT = 47996;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(ROOT, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], {
    stdio: 'ignore', env: { ...process.env, SCRIVISTORIE_FINESTRA_PROVA: SALVATI },
  });
  let exited = false; srv.on('exit', () => { exited = true; });
  await sleep(1000);
  const browser = await chromium.launch();
  const ctx = await browser.newContext({ viewport: { width: 1300, height: 800 }, acceptDownloads: true });
  await ctx.addInitScript(() => { window.__SCRIVISTORIE_APP__ = { server: true }; });
  const page = await ctx.newPage();
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  let downloads = 0; page.on('download', () => { downloads += 1; });
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    assert.strictEqual((await page.textContent('[data-action="shutdown"]')).trim(), '⏻ Esci da Scrivistorie');
    await page.fill('#space-name', 'Romanzi'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const r = page.locator('.space-row').first(); await r.hover(); await r.locator('.add-child').click();
    await page.selectOption('#new-object-dialog select[name=type]', 'libro');
    await page.fill('#new-object-dialog input[name=title]', 'Neve'); await page.click('#new-object-dialog button[type=submit]');
    await page.waitForSelector('.tab.active .tab-title:text("Neve")');
    await page.locator('.pane.active .cs-editor').click();
    await page.keyboard.type('Per chi aspetta.');
    await sleep(900);
    log('libro «Neve» scritto');

    // Esportazione: il file va nella cartella scelta, non nei download del browser.
    await page.click('#details [data-action="export"]');
    await page.selectOption('#export-dialog select[name=format]', 'md');
    await page.click('#export-dialog button[type=submit]');
    await page.waitForSelector('.toast:has-text("Esportato: Neve.md")');
    assert.strictEqual(fs.readFileSync(path.join(SALVATI, 'Neve.md'), 'utf8'), '# Neve\n\nPer chi aspetta.\n');
    assert.ok(await page.isHidden('#export-dialog'));
    assert.ok(await page.locator('.toast .toast-action:text("Mostra nella cartella")').count());
    log('esportato con «salva con nome»:', path.join('salvati', 'Neve.md'));
    // Il pacchetto dello spazio, dal menu ⋮ dello spazio.
    await r.hover(); await r.locator('[data-row-menu]').click();
    await page.click('.row-popup button:text-is("Esporta lo spazio (non cifrato)…")');
    let pkg;
    for (let i = 0; i < 50 && !pkg; i++) { await sleep(100); pkg = fs.readdirSync(SALVATI).find((f) => f.endsWith('.scst')); }
    await page.waitForSelector(`.toast:has-text("Esportato: ${pkg}")`);
    assert.ok(pkg, fs.readdirSync(SALVATI).join(', '));
    assert.strictEqual(JSON.parse(fs.readFileSync(path.join(SALVATI, pkg), 'utf8')).formato, 'scrivistorie-pacchetto');
    log('pacchetto dello spazio salvato:', pkg);
    assert.strictEqual(downloads, 0, 'niente download del browser');
    // Fuori dalla finestra le rotte non servono: un file non salvato dall'app non si mostra.
    const st = await page.evaluate(async () => (await fetch('/api/app/mostra', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ percorso: '/etc/passwd' }) })).status);
    assert.strictEqual(st, 404);

    // Il menu: «Esci da Scrivistorie».
    await page.click('.menu-brand .menu-button');
    assert.strictEqual((await page.textContent('.menu [data-action="shutdown"]')).trim(), 'Esci da Scrivistorie');
    await page.keyboard.press('Escape');
    // Chiudere la finestra: testo in sospeso salvato, server spento.
    await page.locator('.pane.active .cs-editor').click();
    await page.keyboard.press('End');
    await page.keyboard.type(' Fine.');
    await page.evaluate(() => window.__scrivistorieEsci());
    for (let i = 0; i < 40 && !exited; i++) await sleep(100);
    assert.ok(exited, 'il server non si è spento');
    const obj = fs.readdirSync(path.join(DATA, 'spaces')).flatMap((s) => {
      const d = path.join(DATA, 'spaces', s, 'objects');
      return fs.existsSync(d) ? fs.readdirSync(d).map((f) => JSON.parse(fs.readFileSync(path.join(d, f), 'utf8'))) : [];
    }).find((o) => o.fields && o.fields.titolo === 'Neve');
    assert.ok(JSON.stringify(obj.body).includes('Per chi aspetta. Fine.'), JSON.stringify(obj.body));
    log('chiusura: testo salvato, server spento');

    // Di nuovo, con il pacchetto «aperto con l'app» (come un doppio clic): la pagina chiede in
    // quale spazio importarlo.
    const srv2 = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], {
      stdio: 'ignore', env: { ...process.env, SCRIVISTORIE_FINESTRA_PROVA: SALVATI, SCRIVISTORIE_FINESTRA_APRI: path.join(SALVATI, pkg) },
    });
    try {
      await sleep(1000);
      await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
      if (!/\/s\//.test(page.url())) await page.click('.space-list a:has-text("Romanzi")');
      await page.waitForSelector('#opened-package-dialog');
      assert.ok((await page.textContent('#opened-package-dialog')).includes(pkg));
      assert.strictEqual(await page.$eval('#opened-package-dialog select[name=spazio] option:checked', (o) => o.textContent), 'Romanzi');
      await page.screenshot({ path: path.join(ROOT, 'pacchetto-aperto.png') });
      await page.click('#opened-package-dialog button[type=submit]');
      await page.waitForSelector('.toast:has-text("Importati")');
      assert.ok(await page.isHidden('#opened-package-dialog'));
      assert.deepStrictEqual((await page.evaluate(async () => (await fetch('/api/app/aperti')).json())).file, []);
      await page.waitForFunction(() => document.querySelectorAll('.tree .row .title').length >= 2);
      const titles = await page.$$eval('.tree .row .title', (l) => l.map((x) => x.textContent.trim()));
      assert.strictEqual(titles.filter((t) => t === 'Neve').length, 2, titles.join(', '));
      log('pacchetto aperto con l\'app: importato nello spazio scelto');
      // La cartella di lavoro con la finestra di dialogo del sistema (qui: una risposta fissa).
      const r = await page.evaluate(async () => (await fetch('/api/app/scegli-cartella', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: '{}' })).json());
      assert.strictEqual(r.percorso, path.join(SALVATI, 'cartella-scelta'));
      // Un file che non è in coda non si legge.
      const st2 = await page.evaluate(async () => (await fetch('/api/app/aperti/leggi', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ percorso: '/etc/hostname' }) })).status);
      assert.strictEqual(st2, 404);
    } finally {
      srv2.kill();
    }
    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    await page.screenshot({ path: path.join(ROOT, 'errore.png') }).catch(() => {});
    console.log('ERRORE', e.message, errs);
    process.exitCode = 1;
  } finally {
    await browser.close(); if (!exited) srv.kill();
  }
})();
