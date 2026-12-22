// Prova nel browser della pagina di scrittura: è più chiara dello sfondo, la larghezza si
// cambia dal menu Vista e dal pulsante ⟷ (stretta → media → piena, e si ricorda), un clic
// accanto alla pagina mette il cursore nel testo e si scrive.
// Uso: node web/e2e/pagina.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const { randomUUID } = require('crypto');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'pagina-data'); const PORT = 48111;
const SHOTS = path.join(SP, 'pagina-shots');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);
const par = (text) => ({ id: randomUUID(), type: 'paragraph', content: [{ text }] });

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  fs.mkdirSync(SHOTS, { recursive: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 2200, height: 900 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'Racconti'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const space = page.url().split('/s/')[1];
    await page.evaluate(async ([space, body]) => {
      const r = await fetch(`/api/spaces/${space}/objects`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'capitolo', fields: { titolo: 'La baita' }, body }) });
      if (!r.ok) throw new Error(await r.text());
    }, [space, [par('Il vento batteva sulle assi.'), par('Nessuno rispondeva.')]]);
    await page.reload();
    await page.locator('.row:has(.title:text-is("La baita"))').click();
    await page.waitForSelector('.pane.active .cs-editor:has-text("vento")');

    // 1. La pagina ha un colore diverso dallo sfondo che la circonda.
    const colors = await page.evaluate(() => {
      const ed = document.querySelector('.pane.active .cs-editor');
      return [getComputedStyle(ed).backgroundColor, getComputedStyle(document.body).backgroundColor];
    });
    log('pagina e sfondo:', colors);
    assert.notStrictEqual(colors[0], colors[1]);
    const width = () => page.$eval('.pane.active .cs-editor', (e) => e.getBoundingClientRect().width);
    const host = () => page.$eval('.pane.active .editor-host', (e) => e.clientWidth);
    const stretta = await width();
    await page.screenshot({ path: path.join(SHOTS, '1-stretta.png') });

    // 2. Il pulsante ⟷: media, poi piena (quasi tutto il pannello), poi di nuovo stretta.
    await page.click('.pane.active .toolbar [data-cmd="width"]');
    const media = await width();
    assert.ok(media > stretta + 50, `media ${media} > stretta ${stretta}`);
    await page.click('.pane.active .toolbar [data-cmd="width"]');
    const piena = await width();
    const h = await host();
    assert.ok(piena > media && piena > h - 80, `piena ${piena}, pannello ${h}`);
    await page.screenshot({ path: path.join(SHOTS, '2-piena.png') });
    // Si ricorda dopo il ricaricamento.
    await page.reload();
    await page.waitForSelector('.pane.active .cs-editor:has-text("vento")');
    assert.strictEqual(await page.evaluate(() => document.documentElement.dataset.editorWidth), 'piena');
    assert.ok(Math.abs((await width()) - piena) < 2);
    // Dal menu Vista: stretta.
    await page.click('.menu-button:text("Vista")');
    await page.click('[data-width-set="stretta"]');
    assert.ok(Math.abs((await width()) - stretta) < 2);
    log('larghezze:', Math.round(stretta), Math.round(media), Math.round(piena));

    // 3. Un clic lontano dalla pagina, all'altezza del secondo paragrafo: si scrive lì.
    const p2 = await page.locator('.pane.active .cs-editor p', { hasText: 'Nessuno' }).boundingBox();
    const ed = await page.locator('.pane.active .cs-editor').boundingBox();
    await page.mouse.click(ed.x + ed.width + 60, p2.y + p2.height / 2);
    await page.keyboard.type(' Fuori, la neve.');
    await page.waitForSelector('.pane.active .cs-editor p:text-is("Nessuno rispondeva. Fuori, la neve.")');
    // E sotto la fine del testo: si scrive in fondo.
    await page.mouse.click(ed.x - 60, ed.y + ed.height + 30);
    await page.keyboard.type('!');
    await page.waitForSelector('.pane.active .cs-editor p:text-is("Nessuno rispondeva. Fuori, la neve.!")');
    log('clic accanto alla pagina: il cursore va nel testo');
    await page.screenshot({ path: path.join(SHOTS, '3-clic.png') });
    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    await page.screenshot({ path: path.join(SHOTS, 'errore.png') }).catch(() => {});
    console.log('ERRORE', e.message, errs);
    process.exitCode = 1;
  } finally {
    await browser.close(); srv.kill();
  }
})();
