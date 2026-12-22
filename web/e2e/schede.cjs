// Prova nel browser del trascinamento delle schede: riordino nella barra, spostamento in un
// altro pannello (barra e centro), divisione trascinando sui bordi (destra, sotto, sinistra),
// chiusura del pannello rimasto vuoto, testo e grafo che sopravvivono allo spostamento,
// Esc che annulla, disposizione ricordata dopo il ricaricamento.
// Uso: node web/e2e/schede.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'schede-data'); const PORT = 47994;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const create = async (title) => {
    const r = page.locator('.space-row').first(); await r.hover(); await r.locator('.add-child').click();
    await page.selectOption('#new-object-dialog select[name=type]', 'appunto');
    await page.fill('#new-object-dialog input[name=title]', title); await page.click('#new-object-dialog button[type=submit]');
    await page.waitForSelector(`.tab.active .tab-title:text("${title}")`);
  };
  // Le schede di ogni pannello, da sinistra a destra e dall'alto in basso, con la posizione.
  const layout = () => page.$$eval('.pane', (ps) => ps.map((p) => {
    const r = p.getBoundingClientRect();
    return { x: Math.round(r.left), y: Math.round(r.top), tabs: [...p.querySelectorAll('.tab-title')].map((t) => t.textContent), active: p.querySelector('.tab.active .tab-title')?.textContent };
  }));
  const tabs = async () => (await layout()).map((p) => p.tabs);
  const tab = (title) => page.locator('.pane .tab', { has: page.locator(`.tab-title:text-is("${title}")`) });
  const center = async (loc) => { const b = await loc.boundingBox(); return [b.x + b.width / 2, b.y + b.height / 2]; };
  const drag = async (from, x, y, { escape = false } = {}) => {
    const [fx, fy] = await center(from);
    await page.mouse.move(fx, fy); await page.mouse.down();
    await page.mouse.move(fx + 10, fy + 5, { steps: 3 });
    await page.mouse.move(x, y, { steps: 8 });
    if (escape) await page.keyboard.press('Escape');
    await page.mouse.up(); await sleep(250);
  };
  const paneBox = async (i) => (await page.locator('.pane').nth(i).boundingBox());
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'S'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    await create('Alfa'); await create('Beta'); await create('Gamma');
    // Testo in Beta, per controllare che resti dopo gli spostamenti.
    await tab('Beta').click(); await page.click('.pane.active .cs-editor'); await page.keyboard.type('Testo di Beta');
    await page.waitForSelector('.pane.active .pane-status[data-status="saved"]');
    await tab('Gamma').click();
    assert.deepStrictEqual(await tabs(), [['Alfa', 'Beta', 'Gamma']]);

    // Riordino: Gamma prima di Alfa.
    const a = await tab('Alfa').boundingBox();
    await drag(tab('Gamma'), a.x + 5, a.y + a.height / 2);
    assert.deepStrictEqual(await tabs(), [['Gamma', 'Alfa', 'Beta']]);
    assert.strictEqual((await layout())[0].active, 'Gamma', 'resta attiva la scheda trascinata');

    // Esc annulla.
    let b = await paneBox(0);
    await drag(tab('Beta'), b.x + b.width - 10, b.y + b.height / 2, { escape: true });
    assert.deepStrictEqual(await tabs(), [['Gamma', 'Alfa', 'Beta']]);

    // Sul bordo destro: pannello nuovo a destra con Beta.
    await drag(tab('Beta'), b.x + b.width - 15, b.y + b.height / 2);
    let l = await layout();
    log('dopo il bordo destro:', JSON.stringify(l.map((p) => p.tabs)));
    assert.deepStrictEqual(l.map((p) => p.tabs), [['Gamma', 'Alfa'], ['Beta']]);
    assert.ok(l[1].x > l[0].x && l[1].y === l[0].y, 'a destra');
    assert.strictEqual(await page.locator('.pane.active .cs-editor').textContent(), 'Testo di Beta');

    // Sulla barra dell'altro pannello: Alfa va dopo Beta.
    const bar = await page.locator('.pane').nth(1).locator('.pane-tabs').boundingBox();
    await drag(tab('Alfa'), bar.x + bar.width - 20, bar.y + bar.height / 2);
    assert.deepStrictEqual(await tabs(), [['Gamma'], ['Beta', 'Alfa']]);

    // L'unica scheda del primo pannello sul bordo basso del secondo: il primo si chiude.
    b = await paneBox(1);
    await drag(tab('Gamma'), b.x + b.width / 2, b.y + b.height - 15);
    l = await layout();
    assert.deepStrictEqual(l.map((p) => p.tabs), [['Beta', 'Alfa'], ['Gamma']]);
    assert.ok(l[1].y > l[0].y && l[1].x === l[0].x, 'sotto');

    // Al centro del pannello in alto: Gamma lo raggiunge, il pannello in basso si chiude.
    b = await paneBox(0);
    await drag(tab('Gamma'), b.x + b.width / 2, b.y + b.height / 2);
    assert.deepStrictEqual(await tabs(), [['Beta', 'Alfa', 'Gamma']]);

    // Il grafo dello spazio, trascinato sul bordo sinistro.
    await page.click('.menu-button:text("Vista")'); await page.click('.menu-items [data-action="graph-space"]');
    await page.waitForSelector('.tab.tab-graph');
    l = await layout();
    const graphPane = l.findIndex((p) => p.tabs.includes('Grafo · spazio'));
    // Prima lo si riporta nello stesso pannello degli altri, poi lo si stacca a sinistra.
    const other = graphPane === 0 ? 1 : 0;
    const ob = await paneBox(other);
    await drag(page.locator('.tab.tab-graph'), ob.x + ob.width / 2, ob.y + ob.height / 2);
    assert.deepStrictEqual(await tabs(), [['Beta', 'Alfa', 'Gamma', 'Grafo · spazio']]);
    b = await paneBox(0);
    await drag(page.locator('.tab.tab-graph'), b.x + 15, b.y + b.height / 2);
    l = await layout();
    assert.deepStrictEqual(l.map((p) => p.tabs), [['Grafo · spazio'], ['Beta', 'Alfa', 'Gamma']]);
    assert.ok(l[0].x < l[1].x, 'il grafo a sinistra');
    await page.waitForFunction(() => document.querySelector('.pane .graph-canvas')?.graphView?.cy.nodes().length >= 0);
    await page.screenshot({ path: path.join(SP, 'schede.png') });

    // Dopo il ricaricamento la disposizione resta.
    await page.reload(); await page.waitForSelector('.pane .tab');
    assert.deepStrictEqual(await tabs(), [['Grafo · spazio'], ['Beta', 'Alfa', 'Gamma']]);
    await tab('Beta').click();
    await page.waitForFunction(() => document.querySelector('.pane.active .cs-editor')?.textContent === 'Testo di Beta');

    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error('ERRORE', e.message, errs); process.exitCode = 1;
    await page.screenshot({ path: path.join(SP, 'schede.png') });
  } finally { await browser.close(); srv.kill(); }
})();
