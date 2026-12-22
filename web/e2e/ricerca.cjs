// Prova nel browser della ricerca: un risultato per documento (un documento con la parola in
// tanti paragrafi non nasconde gli altri), il clic su un risultato apre il documento sul punto
// trovato con le parole evidenziate, e «Cerca nel documento» (Ctrl+F) con ↑ ↓ ed Esc.
// Uso: node web/e2e/ricerca.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'ricerca-data'); const PORT = 48091;
const SHOTS = path.join(SP, 'ricerca-shots');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);
const { randomUUID } = require('crypto');
const par = (text) => ({ id: randomUUID(), type: 'paragraph', content: [{ text }] });

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  fs.mkdirSync(SHOTS, { recursive: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'Racconti'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const space = page.url().split('/s/')[1];
    const create = (title, body) => page.evaluate(async ([space, title, body]) => {
      const r = await fetch(`/api/spaces/${space}/objects`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'capitolo', fields: { titolo: title }, body }) });
      if (!r.ok) throw new Error(await r.text());
      return (await r.json()).object.id;
    }, [space, title, body]);
    await create('Il conciatore', Array.from({ length: 35 }, (_, i) => par(`La pelle numero ${i + 1}, conciata con cura.`)));
    const lungo = Array.from({ length: 60 }, (_, i) => par(`Riga ${i + 1} del racconto, senza la parola cercata.`));
    lungo.push(par('Alla fine aveva la Pelle bruciata dal sole.'));
    lungo.push(par('Ultima riga.'));
    await create('Stella rossa', lungo);
    await page.reload();

    // 1. Ricerca: tutti e due i documenti, con il numero di paragrafi.
    await page.click('button[data-view="search"]');
    await page.fill('#search-input', 'pelle');
    await page.waitForFunction(() => document.querySelectorAll('.search-results > li').length === 2, null, { timeout: 10000 });
    const rows = await page.$$eval('.search-results > li', (ls) => ls.map((l) => l.querySelector('.hit-title').textContent.replace(/\s+/g, ' ').trim()));
    log('risultati:', rows);
    assert.ok(rows.some((r) => r.startsWith('Stella rossa')), 'Stella rossa c\'è');
    assert.ok(rows.some((r) => r.startsWith('Il conciatore') && r.endsWith('35')), 'Il conciatore con 35');
    assert.ok(await page.locator('.search-results .hit-rest', { hasText: 'altri 30' }).count());
    await page.screenshot({ path: path.join(SHOTS, '1-risultati.png') });

    // 1 bis. Come in «testi e note»: tante versioni brevi con la parola, e un libro lungo che la
    // contiene in un paragrafo lungo (meno pertinente per FTS). Il libro c'è lo stesso.
    for (let i = 1; i <= 40; i += 1) await create(`Versione ${i}`, [par(`Gli spazioporti della versione ${i}.`)]);
    const libro = Array.from({ length: 30 }, (_, i) => par(`Capitolo ${i + 1}: ${'una frase lunga del libro che parla di altro, '.repeat(12)}`));
    libro.push(par(`${'Molto testo prima, '.repeat(40)}e di spazioporti ne avevo visti tanti. ${'Molto testo dopo, '.repeat(40)}`));
    await create('Il libro lungo', libro);
    await page.fill('#search-input', '');
    await page.fill('#search-input', 'spazioporti');
    await page.waitForSelector('.search-total:has-text("41 documenti")', { timeout: 10000 });
    assert.ok(await page.locator('.search-results .hit-title', { hasText: 'Il libro lungo' }).count(), 'il libro lungo c\'è');
    log('41 documenti, il libro lungo compreso');
    await page.fill('#search-input', '');
    await page.fill('#search-input', 'pelle');
    await page.waitForSelector('.search-total:has-text("2 documenti")');

    // 2. Un clic su «Stella rossa»: il documento si apre sul punto, con la parola evidenziata.
    await page.click('.search-results a[data-open]:has(.hit-title:has-text("Stella rossa"))');
    await page.waitForSelector('.tab.active .tab-title:text("Stella rossa")');
    await page.waitForSelector('.pane.active .find-bar:not([hidden])');
    await page.waitForSelector('.pane.active .cs-find-current');
    assert.strictEqual(await page.inputValue('.pane.active .find-input'), 'pelle');
    assert.strictEqual(await page.textContent('.pane.active .cs-find-current'), 'Pelle');
    assert.strictEqual(await page.textContent('.pane.active .find-count'), '1 di 1');
    await sleep(400);
    const visible = await page.$eval('.pane.active .cs-find-current', (m) => {
      const r = m.getBoundingClientRect(); const b = m.closest('.pane-body').getBoundingClientRect();
      return r.top >= b.top && r.bottom <= b.bottom;
    });
    assert.ok(visible, 'il punto trovato è visibile');
    await page.screenshot({ path: path.join(SHOTS, '2-sul-punto.png') });
    log('aperto sul punto trovato, evidenziato');

    // La lente nella barra degli strumenti chiude e riapre la ricerca.
    await page.click('.pane.active .toolbar [data-cmd="find"]');
    await page.waitForSelector('.pane.active .find-bar', { state: 'hidden' });
    assert.strictEqual(await page.locator('.pane.active .cs-find').count(), 0);
    await page.click('.pane.active .toolbar [data-cmd="find"]');
    await page.waitForSelector('.pane.active .find-bar:not([hidden]) .find-input:focus');
    await page.waitForSelector('.pane.active .toolbar [data-cmd="find"].is-active');
    await page.keyboard.press('Escape');
    log('la lente apre e chiude');

    // 3. Ctrl+F nel documento: «riga» (senza maiuscole), avanti e indietro, Esc.
    await page.locator('.pane.active .cs-editor').click();
    await page.keyboard.press('Control+f');
    await page.waitForSelector('.pane.active .find-input:focus');
    await page.fill('.pane.active .find-input', 'riga');
    await page.waitForFunction(() => /di 61$/.test(document.querySelector('.pane.active .find-count').textContent));
    const first = await page.textContent('.pane.active .find-count');
    await page.keyboard.press('Enter');
    await page.waitForFunction((f) => document.querySelector('.pane.active .find-count').textContent !== f, first);
    const second = await page.textContent('.pane.active .find-count');
    await page.keyboard.press('Shift+Enter');
    await page.waitForFunction((f) => document.querySelector('.pane.active .find-count').textContent === f, first);
    log('Ctrl+F:', first, '→', second, '→', first);
    assert.strictEqual(await page.locator('.pane.active .cs-find').count(), 61);
    await page.fill('.pane.active .find-input', 'nessunaparola');
    await page.waitForFunction(() => document.querySelector('.pane.active .find-count').textContent === 'nessuno');
    await page.keyboard.press('Escape');
    await page.waitForSelector('.pane.active .find-bar', { state: 'hidden' });
    assert.strictEqual(await page.locator('.pane.active .cs-find').count(), 0);
    log('Esc chiude e toglie le evidenziazioni');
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
