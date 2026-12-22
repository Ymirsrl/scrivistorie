// Prova nel browser della vista Grafo (Cytoscape.js): il gruppo di un elemento (lui, ciò che
// contiene, i collegamenti verso fuori con gli elementi esterni segnati), passaggio a un altro
// gruppo con il clic destro e ritorno con ←, grafo dello spazio dal menu ⋮ dello spazio e dal
// menu Vista, filtri, clic e doppio clic, aggiornamento, ripristino dopo il ricaricamento.
// Uso: node web/e2e/grafo.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'grafo-data'); const PORT = 47995;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const row = (t) => page.locator('.tree .row', { has: page.locator(`.title:text-is("${t}")`) });
  // Lo stato del grafo nel pannello attivo: etichette (con * per gli esterni) e collegamenti.
  const shown = () => page.evaluate(() => {
    const v = document.querySelector('.pane.active .graph-canvas')?.graphView;
    if (!v) return null;
    return { nodes: v.cy.nodes().map((n) => n.data('label') + (n.hasClass('external') ? '*' : '')).sort(), edges: v.cy.edges().length };
  });
  const until = async (pred, what) => {
    for (let i = 0; i < 60; i++) { const s = await shown(); if (s && pred(s)) return s; await sleep(100); }
    throw new Error(`grafo: ${what} — ${JSON.stringify(await shown())}`);
  };
  const emit = (id, ev) => page.evaluate(([id, ev]) => document.querySelector('.pane.active .graph-canvas').graphView.cy.$id(id).emit(ev), [id, ev]);
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'Testi e note'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const space = page.url().match(/\/s\/([0-9a-f-]+)/)[1];
    // Due gruppi separati, più una storia con personaggi. Via API, per fare in fretta.
    const ids = await page.evaluate(async (space) => {
      const post = (url, body) => fetch(url, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) })
        .then((r) => (r.status === 204 ? null : r.json()));
      const named = ['personaggio', 'luogo', 'oggetto'];
      const mk = async (type, t, parent = null) => (await post(`/api/spaces/${space}/objects`, { type, parent, fields: { [named.includes(type) ? 'nome' : 'titolo']: t } })).object.id;
      const cond = await mk('progetto', 'Condizionati');
      const pavlov = await mk('appunto', 'Pavlov', cond);
      const skinner = await mk('appunto', 'Skinner', pavlov);
      const teoria = await mk('progetto', 'Teoria narrativa');
      const arco = await mk('appunto', 'Arco', teoria);
      const altro = await mk('appunto', 'Altro', teoria);
      const libro = await mk('libro', 'Il rifugio');
      const uno = await mk('capitolo', 'Uno', libro);
      const stazione = await mk('scena', 'Stazione', uno);
      const anna = await mk('personaggio', 'Anna');
      const bar = await mk('luogo', 'Bar');
      await mk('appunto', 'Idea');
      const ops = (o, rel, t) => post(`/api/spaces/${space}/ops`, { object: o, ops: [{ op: 'add_relation', rel, target: t }] });
      await ops(pavlov, 'vedi', skinner); await ops(skinner, 'vedi', arco); await ops(arco, 'vedi', altro);
      const link = (owner, rel, target) => post(`/api/spaces/${space}/link`, { owner, rel, target });
      await link(stazione, 'personaggi', anna); await link(stazione, 'luogo', bar);
      return { cond, pavlov, skinner, teoria, arco, altro, libro, stazione, anna, bar };
    }, space);
    await page.reload(); await page.waitForSelector('.tree .row');

    // Il gruppo di «Condizionati»: le sue note, i collegamenti tra loro e Arco (esterno). Non
    // Altro, né Teoria narrativa, né la storia.
    await row('Condizionati').click();
    await page.waitForSelector('#details [data-field] input[value="Condizionati"]');
    await page.click('#details button[data-action="graph"]');
    await page.waitForSelector('.tab.tab-graph.active .tab-title:text("Grafo · Condizionati")');
    let s = await until((x) => x.nodes.length === 4, 'gruppo di Condizionati');
    log('Condizionati:', s.nodes.join(', '));
    assert.deepStrictEqual(s.nodes, ['Arco*', 'Condizionati', 'Pavlov', 'Skinner']);
    assert.match(await page.textContent('.pane.active .graph-focus'), /Gruppo di Condizionati1 collegato fuori/);
    await page.screenshot({ path: path.join(SP, 'grafo.png') });

    // Clic destro su Arco: il suo gruppo (con il genitore e Skinner, esterni); ← per tornare.
    await emit(ids.arco, 'cxttap');
    s = await until((x) => x.nodes.includes('Altro*'), 'gruppo di Arco');
    assert.deepStrictEqual(s.nodes, ['Altro*', 'Arco', 'Skinner*', 'Teoria narrativa*']);
    await page.waitForSelector('.tab.tab-graph .tab-title:text("Grafo · Arco")');
    await page.click('.pane.active .graph-back');
    s = await until((x) => x.nodes.includes('Condizionati'), 'di nuovo Condizionati');

    // Clic: dettagli; doppio clic: apre.
    await emit(ids.skinner, 'tap');
    await page.waitForSelector('#details [data-field] input[value="Skinner"]');
    await emit(ids.pavlov, 'dbltap');
    await page.waitForSelector('.tab.active .tab-title:text("Pavlov")');

    // Una relazione nuova verso fuori si vede senza ricaricare.
    await page.evaluate(async ([space, pavlov, altro]) => {
      await fetch(`/api/spaces/${space}/ops`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ object: pavlov, ops: [{ op: 'add_relation', rel: 'vedi', target: altro }] }) });
    }, [space, ids.pavlov, ids.altro]);
    await page.click('.tab.tab-graph');
    s = await until((x) => x.nodes.includes('Altro*'), 'Altro collegato a Pavlov');

    // Tutto lo spazio: dal menu ⋮ dello spazio.
    await page.locator('.space-row').first().hover();
    await page.locator('.space-row').first().locator('[data-row-menu]').click();
    await page.click('.row-popup button:text("Grafo dello spazio")');
    await page.waitForSelector('.tab.tab-graph .tab-title:text("Grafo · spazio")');
    s = await until((x) => x.nodes.length === 11, 'tutto lo spazio');
    assert.ok(!s.nodes.includes('Idea'), 'senza collegamenti, Idea non c\'è');
    assert.ok(!s.nodes.some((n) => n.endsWith('*')), 'nello spazio intero niente è esterno');
    const legend = await page.$$eval('.graph-type', (l) => l.map((b) => b.textContent.trim()));
    assert.ok(legend.includes('Appunto 5') && legend.includes('Personaggio 1'), legend.join(' | '));
    // Filtri.
    await page.click('.graph-check:has-text("Albero") input');
    s = await until((x) => !x.nodes.includes('Il rifugio'), 'senza albero');
    await page.click('.graph-type[data-type="appunto"]');
    s = await until((x) => !x.nodes.includes('Arco'), 'senza appunti');
    assert.deepStrictEqual(s.nodes, ['Anna', 'Bar', 'Stazione']);
    await page.click('.graph-type[data-type="appunto"]'); await page.click('.graph-check:has-text("Albero") input');
    await page.click('.graph-check:has-text("Senza collegamenti") input');
    await until((x) => x.nodes.includes('Idea'), 'con gli isolati');
    await page.click('.graph-check:has-text("Senza collegamenti") input');

    // Dal menu Vista: il gruppo dell'elemento scelto nel grafo, poi lo spazio.
    await emit(ids.stazione, 'tap');
    await page.waitForSelector('#details [data-field] input[value="Stazione"]');
    await page.click('.menu-button:text("Vista")'); await page.click('.menu-items [data-action="graph"]');
    s = await until((x) => x.nodes.length === 4, 'gruppo di Stazione');
    assert.deepStrictEqual(s.nodes, ['Anna*', 'Bar*', 'Stazione', 'Uno*']);
    assert.strictEqual(await page.locator('.tab.tab-graph').count(), 1, 'una sola scheda grafo per spazio');

    // Dopo il ricaricamento la scheda torna sul suo gruppo.
    await page.reload();
    await page.click('.tab.tab-graph');
    s = await until((x) => x.nodes.length === 4, 'dopo il ricaricamento');
    assert.match(await page.textContent('.tab.tab-graph'), /Grafo · Stazione/);
    await page.click('.menu-button:text("Vista")'); await page.click('.menu-items [data-action="graph-space"]');
    await until((x) => x.nodes.length === 11, 'spazio dal menu Vista');
    await page.screenshot({ path: path.join(SP, 'grafo-2.png') });

    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error('ERRORE', e.message, errs); process.exitCode = 1;
    await page.screenshot({ path: path.join(SP, 'grafo.png') });
  } finally { await browser.close(); srv.kill(); }
})();
