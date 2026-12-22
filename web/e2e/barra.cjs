// Prova nel browser della barra degli strumenti: grassetto, titolo, elenco, collegamento,
// cambio di scena, annulla; stato dei pulsanti e file salvato. Due pannelli, una barra ciascuno.
// Uso: node web/e2e/barra.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'barra-data'); const PORT = 47992;
// La cartella dello spazio creato dalla prova (non quella del cestino).
const userSpace = (data) => require('fs').readdirSync(require('path').join(data, 'spaces'))
  .find((d) => !/"kind": "trash"/.test(require('fs').readFileSync(require('path').join(data, 'spaces', d, 'space.json'), 'utf8')));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1300, height: 800 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const body = () => {
    const dir = path.join(DATA, 'spaces', userSpace(DATA), 'objects');
    const o = fs.readdirSync(dir).map((f) => JSON.parse(fs.readFileSync(path.join(dir, f)))).find((x) => x.fields.titolo === 'Testo');
    return o.body;
  };
  const tb = (cmd) => page.locator(`.pane.active .toolbar [data-cmd="${cmd}"]`);
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'S'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    // Il dialogo propone Progetto e Libro come voci distinte.
    const r = page.locator('.space-row').first(); await r.hover(); await r.locator('.add-child').click();
    const types = await page.locator('#new-object-dialog select[name=type] option').allTextContents();
    log('tipi:', types.join(', '));
    assert.ok(types.includes('Progetto') && types.includes('Libro') && !types.some((t) => t.includes('(libro)')));
    await page.fill('#new-object-dialog input[name=title]', 'Testo'); await page.click('#new-object-dialog button[type=submit]');
    await page.waitForSelector('.pane.active .toolbar');

    const ed = page.locator('.pane.active .cs-editor'); await ed.click();
    await page.keyboard.type('Titolo del capitolo');
    await page.selectOption('.pane.active .toolbar .tb-block', 'h2');
    await page.keyboard.press('End'); await page.keyboard.press('Enter');
    assert.strictEqual(await page.inputValue('.pane.active .tb-block'), 'p');
    await tb('bold').click(); await page.keyboard.type('forte');
    assert.ok(await tb('bold').evaluate((b) => b.classList.contains('is-active')), 'grassetto attivo');
    await tb('bold').click(); await page.keyboard.type(' e normale');
    await page.keyboard.press('Enter'); await tb('sceneBreak').click();
    await tb('bulletList').click(); await page.keyboard.type('voce');
    // collegamento sulla parola "voce"
    await page.keyboard.press('Shift+Home'); await tb('link').click();
    await page.fill('.pane.active .tb-link-input', 'https://example.org'); await page.keyboard.press('Enter');
    assert.ok(await tb('link').evaluate((b) => b.classList.contains('is-active')), 'collegamento attivo');
    await sleep(1500);
    const b = body();
    log('blocchi:', b.map((x) => x.type).join(', '));
    assert.deepStrictEqual(b.map((x) => x.type).slice(0, 4), ['heading', 'paragraph', 'scene_break', 'list']);
    assert.strictEqual(b[0].level, 2);
    assert.deepStrictEqual(b[1].content[0], { text: 'forte', marks: ['strong'] });
    assert.ok(JSON.stringify(b[3]).includes('https://example.org'));

    // Annulla toglie l'ultima modifica.
    await tb('undo').click(); await sleep(1500);
    assert.ok(!JSON.stringify(body()).includes('example.org'), 'annulla ha tolto il collegamento');

    // Un secondo pannello ha la sua barra, e i comandi vanno al suo editor.
    await page.keyboard.press('Control+\\'); await page.waitForFunction(() => document.querySelectorAll('.toolbar').length === 2);
    await page.screenshot({ path: path.join(SP, 'barra.png') });
    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error('ERRORE', e.message, errs); process.exitCode = 1;
    await page.screenshot({ path: path.join(SP, 'barra.png') });
  } finally { await browser.close(); srv.kill(); }
})();
