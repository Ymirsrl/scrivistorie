// Prova nel browser delle lingue aggiunte (docs/lingua.md): si prepara un pacchetto `de` non
// ufficiale (da `locales/en`, con un messaggio cambiato e uno tolto), lo si installa da
// Vista → Lingue… confermando l'avviso «non ufficiale», si sceglie Deutsch dal menu, si vede il
// messaggio cambiato e uno caduto sull'inglese; poi si toglie la lingua e si torna all'italiano.
// Uso: NODE_PATH=… node web/e2e/lingue.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn, execFileSync } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'lingue-data'); const PORT = 47992;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  fs.mkdirSync(DATA, { recursive: true });
  // Il pacchetto: i testi inglesi con «Dictionaries…» cambiato e «Full page» tolto.
  const src = path.join(SP, 'lingue-ftl'); fs.rmSync(src, { recursive: true, force: true }); fs.mkdirSync(src, { recursive: true });
  const root = path.resolve(__dirname, '../../locales/en');
  for (const f of fs.readdirSync(root).filter((f) => f.endsWith('.ftl'))) {
    let testo = fs.readFileSync(path.join(root, f), 'utf8');
    if (f === 'interfaccia.ftl') {
      assert.ok(/^menu-dictionaries = .*$/m.test(testo) && /^menu-width-full = .*\n/m.test(testo));
      testo = testo.replace(/^menu-dictionaries = .*$/m, 'menu-dictionaries = Wörterbücher…').replace(/^menu-width-full = .*\n/m, '');
    }
    fs.writeFileSync(path.join(src, f), testo);
  }
  const pacco = path.join(SP, 'de.lingua.json');
  execFileSync(path.join(path.dirname(BIN), 'scrivistorie-server'), ['lingua', 'pacchetto', src, '--lingua', 'de', '--nome', 'Deutsch', '--versione', '1', '--out', pacco], { stdio: 'inherit' });

  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], { stdio: 'ignore' });
  await sleep(1500);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1300, height: 900 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const apriVista = (nome) => page.locator('.menu-button', { hasText: nome }).first().click();
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'S'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);

    // Vista → Lingue…: ci sono le due incorporate, niente catalogo.
    await apriVista('Vista');
    await page.click('[data-action="languages"]');
    await page.waitForSelector('.lingue-dialog [data-lingua="it"]');
    assert.ok(await page.locator('.lingue-dialog [data-lingua="en"]').isVisible());
    assert.strictEqual(await page.locator('.lingue-catalogo').isVisible(), false);
    assert.strictEqual(await page.locator('.lingue-dialog [data-lingua="de"]').count(), 0);

    // Installa da file: l'avviso «non ufficiale», con l'anteprima; annullando non si installa.
    await page.setInputFiles('[data-lingue-file]', pacco);
    await page.waitForSelector('.lingue-conferma');
    const avviso = await page.textContent('.lingue-conferma');
    assert.ok(avviso.includes('non è firmato dal progetto Scrivistorie'), avviso);
    assert.ok(avviso.includes('Deutsch'), avviso);
    await page.click('[data-lingue-annulla]');
    assert.strictEqual(await page.locator('.lingue-conferma').count(), 0);
    const elenco = await page.evaluate(() => fetch('/api/lingue').then((r) => r.json()));
    assert.ok(!elenco.lingue.some((l) => l.tag === 'de'));
    log('annullato: niente installato');

    // Di nuovo, confermando.
    await page.setInputFiles('[data-lingue-file]', pacco);
    await page.waitForSelector('.lingue-conferma');
    await Promise.all([page.waitForEvent('load'), page.click('[data-lingue-conferma]')]);
    await page.waitForSelector('[data-ui-lang="de"]', { state: 'attached' });
    log('installata');

    // Deutsch dal menu: messaggio cambiato, messaggio tolto che cade sull'inglese.
    await apriVista('Vista');
    await Promise.all([page.waitForEvent('load'), page.click('[data-ui-lang="de"]')]);
    assert.strictEqual(await page.getAttribute('html', 'lang'), 'de');
    assert.strictEqual((await page.textContent('[data-action="dictionaries"]')).trim(), 'Wörterbücher…');
    assert.strictEqual((await page.textContent('[data-width-set="piena"]')).trim(), 'Full page (the whole pane)');
    // Anche nel frontend (t() dal pacchetto): il dialogo dei dizionari.
    await page.locator('.menu-button', { hasText: 'View' }).first().click();
    await page.click('[data-action="dictionaries"]');
    await page.waitForSelector('.dictionaries-dialog');
    log('in tedesco');
    await page.keyboard.press('Escape');

    // Togliere la lingua in uso: si torna all'italiano.
    await page.locator('.menu-button', { hasText: 'View' }).first().click();
    await page.click('[data-action="languages"]');
    await page.waitForSelector('.lingue-dialog [data-lingua="de"]');
    assert.ok((await page.textContent('.lingue-dialog [data-lingua="de"]')).includes('Deutsch'));
    await Promise.all([page.waitForEvent('load'), page.click('[data-lingua-togli="de"]')]);
    assert.strictEqual(await page.getAttribute('html', 'lang'), 'it');
    assert.strictEqual(await page.locator('[data-ui-lang="de"]').count(), 0);
    log('tolta, di nuovo in italiano');

    // Il pacchetto base: lo si scarica dal dialogo, si compila con `unzip`/`zip` di sistema
    // (lingua.toml e un testo cambiato), si reinstalla da «Installa da file…» e si sceglie.
    await page.locator('.menu-button', { hasText: 'Vista' }).first().click();
    await page.click('[data-action="languages"]');
    await page.waitForSelector('.lingue-dialog [data-lingue-base]');
    const [scarico] = await Promise.all([page.waitForEvent('download'), page.click('[data-lingue-base]')]);
    assert.ok(/^scrivistorie-lingua-base-.+\.zip$/.test(scarico.suggestedFilename()), scarico.suggestedFilename());
    const base = path.join(SP, 'lingue-base.zip'); await scarico.saveAs(base);
    const cartella = path.join(SP, 'lingue-base'); fs.rmSync(cartella, { recursive: true, force: true });
    execFileSync('unzip', ['-q', base, '-d', cartella]);
    assert.deepStrictEqual(fs.readdirSync(cartella).sort(), ['LEGGIMI.txt', 'README.txt', 'interfaccia.ftl', 'lingua.toml', 'schema.ftl', 'server.ftl', 'web.ftl']);
    assert.ok(fs.readFileSync(path.join(cartella, 'LEGGIMI.txt'), 'utf8').includes('COME TRADURRE SCRIVISTORIE'));
    assert.ok(fs.readFileSync(path.join(cartella, 'README.txt'), 'utf8').includes('HOW TO TRANSLATE SCRIVISTORIE'));
    const toml = path.join(cartella, 'lingua.toml');
    fs.writeFileSync(toml, fs.readFileSync(toml, 'utf8').replace('lingua = ""', 'lingua = "fr"').replace('nome = ""', 'nome = "Français"'));
    const ftl = path.join(cartella, 'interfaccia.ftl'); const testo = fs.readFileSync(ftl, 'utf8');
    assert.ok(/^menu-dictionaries = .*$/m.test(testo));
    fs.writeFileSync(ftl, testo.replace(/^menu-dictionaries = .*$/m, 'menu-dictionaries = Dictionnaires…'));
    const compilato = path.join(SP, 'fr.zip'); fs.rmSync(compilato, { force: true });
    execFileSync('zip', ['-q', '-j', compilato, ...fs.readdirSync(cartella).map((f) => path.join(cartella, f))]);
    await page.setInputFiles('[data-lingue-file]', compilato);
    await page.waitForSelector('.lingue-conferma');
    assert.ok((await page.textContent('.lingue-conferma')).includes('Français'));
    await Promise.all([page.waitForEvent('load'), page.click('[data-lingue-conferma]')]);
    await page.waitForSelector('[data-ui-lang="fr"]', { state: 'attached' });
    await apriVista('Vista');
    await Promise.all([page.waitForEvent('load'), page.click('[data-ui-lang="fr"]')]);
    assert.strictEqual(await page.getAttribute('html', 'lang'), 'fr');
    assert.strictEqual((await page.textContent('[data-action="dictionaries"]')).trim(), 'Dictionnaires…');
    log('pacchetto base compilato e installato');

    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error(e); fs.mkdirSync(path.join(SP, 'lingue-shots'), { recursive: true }); await page.screenshot({ path: path.join(SP, 'lingue-shots', 'lingue.png') }); process.exitCode = 1;
  } finally {
    await browser.close(); srv.kill();
  }
})();
