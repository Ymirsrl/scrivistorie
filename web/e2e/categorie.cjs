// Prova nel browser di categorie e tag:
// - menu Categorie → Gestisci: le categorie di sistema; una pubblica con una figlia, una personale;
// - nei dettagli: un tag personale (Invio) e una categoria (menu); togliere un tag;
// - la scheda «Categorie» della colonna sinistra: albero con i conteggi, elenco per categoria e
//   per tag; la ricerca trova i propri tag.
// Uso: node web/e2e/categorie.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'categorie-data'); const PORT = 48055; const BASE = `http://127.0.0.1:${PORT}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1400, height: 950 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  page.on('dialog', (d) => { errs.push(`dialogo del browser: ${d.message()}`); d.dismiss(); });
  if (process.env.DEBUG) page.on('response', async (r) => { if (r.url().includes('/labels')) console.log('labels', r.status(), r.request().postData()); });
  const api = (method, url, body) => page.evaluate(async ([m, u, b]) => {
    const r = await fetch(u, { method: m, headers: { 'Content-Type': 'application/json' }, body: b ? JSON.stringify(b) : undefined });
    return { status: r.status, json: await r.json().catch(() => null) };
  }, [method, url, body]);
  try {
    await page.goto(`${BASE}/?token=t`);
    const sp = (await api('POST', '/api/spaces', { name: 'Romanzo' })).json.id;
    await api('POST', `/api/spaces/${sp}/objects`, { type: 'scena', fields: { titolo: 'Il rifugio' },
      body: [{ id: '01a1a240-0000-7000-8000-0000000005c1', type: 'paragraph', content: [{ text: 'Anna entrò nel rifugio.' }] }] });
    await page.goto(`${BASE}/s/${sp}`);

    // 1. Gestire le categorie.
    await page.click('.menu-button:text("Categorie")');
    await page.click('[data-action="categories"]');
    await page.waitForSelector('#categories-dialog .cat-manage-row:has(.cat-name:text-is("Stato del lavoro")) .cat-kind:text("di sistema")');
    const nuova = async (nome, dentro, tipo) => {
      await page.fill('#categories-dialog input[name=nome]', nome);
      if (dentro) await page.selectOption('#categories-dialog select[name=genitore]', { label: dentro });
      await page.selectOption('#categories-dialog select[name=tipo]', tipo);
      await page.click('#categories-dialog button:text("Aggiungi")');
      await page.waitForSelector(`#categories-dialog .cat-manage-row:has(.cat-name:text-is("${nome}"))`);
    };
    await nuova('Luoghi', '', 'pubblica');
    await nuova('Montagna', 'Luoghi', 'pubblica');
    await nuova('Da rileggere', '', 'personale');
    const monti = page.locator('#categories-dialog .cat-manage-row:has(.cat-name:text-is("Montagna"))');
    assert.equal(await monti.getAttribute('style'), '--depth: 1');
    if (process.env.SHOT) await page.screenshot({ path: path.join(SP, 'categorie-gestione-shot.png') });
    await page.click('#categories-dialog .dialog-title-row button');
    log('categorie create');

    // 2. Nei dettagli: un tag e una categoria.
    await page.click('.tree .row .title:text("Il rifugio")');
    await page.waitForSelector('#details .field-tags input[name=tag]');
    await page.fill('#details .field-tags input[name=tag]', 'neve, Montagne');
    await page.press('#details .field-tags input[name=tag]', 'Enter');
    await page.waitForSelector('#details .tag-chip:has-text("#neve")');
    await page.waitForSelector('#details .tag-chip:has-text("#Montagne")');
    await page.click('#details .tag-chip:has-text("#Montagne") .chip-x');
    await page.waitForFunction(() => !document.querySelector('#details .tag-chip')?.textContent.includes('Montagne') && document.querySelectorAll('#details .tag-chip').length === 1);
    await page.selectOption('#details select[name=categoria]', { label: 'Luoghi › Montagna' });
    await page.waitForSelector('#details .cat-chip:has-text("Luoghi › Montagna")');
    if (process.env.SHOT) await page.screenshot({ path: path.join(SP, 'categorie-dettagli-shot.png') });
    log('tag e categoria nei dettagli');

    // Un aggiornamento del pannello che arriva mentre si scrive non cancella il testo.
    let arrivata; const risposta = new Promise((r) => { arrivata = r; });
    await page.route('**/details', async (route) => { await sleep(400); await route.continue(); arrivata(); }, { times: 1 });
    await page.evaluate(() => { document.activeElement.blur(); window.scrivistorie.refreshDetails(); });
    await page.click('#details .field-tags .label-add input[name=tag]');
    await page.keyboard.type('valanga');
    await risposta; await sleep(300);
    assert.equal(await page.inputValue('#details .field-tags .label-add input[name=tag]'), 'valanga');
    await page.keyboard.press('Enter');
    await page.waitForSelector('#details .tag-chip:has-text("#valanga")');
    log('il testo scritto resta quando arriva un aggiornamento');

    // 3. La scheda Categorie: conteggi, elenco per categoria e per tag.
    await page.click('.view-tabs [data-view="categories"]');
    await page.waitForSelector('#categories .cat-row:has-text("Luoghi") .count:text("1")');
    await page.click('#categories .cat-row a:text("Luoghi")');
    await page.waitForSelector('#cat-results .search-results a:has-text("Il rifugio")');
    await page.click('#categories .tag-link:has-text("#neve")');
    await page.waitForSelector('#cat-results .cat-results-h:has-text("#neve")');
    await page.waitForSelector('#cat-results .search-results a:has-text("Il rifugio")');
    if (process.env.SHOT) await page.screenshot({ path: path.join(SP, 'categorie-scheda-shot.png') });
    log('raggruppamenti per categoria e per tag');

    // 4. La ricerca trova i propri tag.
    await page.click('.view-tabs [data-view="search"]');
    await page.fill('#search-input', 'neve');
    await page.waitForSelector('#search-results a:has-text("Il rifugio") mark:text("#neve")');
    log('ricerca per tag');

    assert.deepEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.log('ERRORE', e.message, errs);
    await page.screenshot({ path: path.join(SP, 'categorie-err.png') }).catch(() => {});
    process.exitCode = 1;
  } finally {
    await browser.close(); srv.kill();
  }
})();
