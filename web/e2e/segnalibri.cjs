// Prova nel browser dei segnalibri (segnalibri.js): su una parola selezionata e sul punto del
// cursore, con titolo e colore; l'elenco nella colonna di destra porta al punto, cambia
// titolo e colore, toglie. Restano dopo aver ricaricato la pagina.
// Uso: node web/e2e/segnalibri.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const { randomUUID } = require('crypto');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'segnalibri-data'); const PORT = 48151;
const SHOTS = path.join(SP, 'segnalibri-shots');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  fs.mkdirSync(SHOTS, { recursive: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'Segnalibri'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const space = page.url().split('/s/')[1];
    const body = [
      { id: randomUUID(), type: 'paragraph', content: [{ text: 'Il ghiaione si mosse di notte, senza rumore.' }] },
      { id: randomUUID(), type: 'paragraph', content: [{ text: 'Poi tutti uscirono dal rifugio.' }] },
    ];
    const id = await page.evaluate(async ([space, body]) => {
      const r = await fetch(`/api/spaces/${space}/objects`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'capitolo', fields: { titolo: 'La frana' }, body }) });
      return (await r.json()).object.id;
    }, [space, body]);
    const saved = () => page.evaluate(async ([space, id]) => (await (await fetch(`/api/spaces/${space}/objects/${id}`)).json()).object.body, [space, id]);
    await page.reload();
    await page.click(`.row[data-open="${id}"]`);
    const ed = '.pane.active .cs-editor';
    await page.waitForSelector(`${ed}:has-text("ghiaione")`);

    // 1. Doppio clic su «notte» (la seleziona), 🔖, titolo e colore rosa.
    const box = await page.evaluate((ed) => {
      const p = document.querySelector(`${ed} p`);
      const node = p.firstChild; const i = node.textContent.indexOf('notte');
      const r = document.createRange(); r.setStart(node, i); r.setEnd(node, i + 5);
      const b = r.getBoundingClientRect(); return { x: b.x + b.width / 2, y: b.y + b.height / 2 };
    }, ed);
    await page.mouse.dblclick(box.x, box.y);
    await page.click('.pane.active [data-cmd="bookmark"]');
    await page.waitForSelector('.bookmark-dialog[open]');
    assert.ok((await page.locator('.bookmark-dialog .bm-quote').innerText()).includes('notte'));
    await page.fill('.bookmark-dialog input[name="title"]', 'La frana');
    await page.click('.bookmark-dialog .bm-swatch.bm-rosa');
    await page.screenshot({ path: path.join(SHOTS, '1-dialogo.png') });
    await page.click('.bookmark-dialog button[type="submit"]');
    await page.waitForSelector(`${ed} .cs-bookmark.bm-rosa:text-is("notte")`);
    await page.waitForSelector('#details .bookmark-list li.bm-rosa:has-text("La frana")', { timeout: 10000 });
    log('segnalibro sulla parola, rosa, con titolo');

    // 2. Il cursore alla fine del secondo paragrafo, 🔖 senza titolo: un punto ⚑, colore nuovo.
    await page.click(`${ed} p:nth-of-type(2)`);
    await page.keyboard.press('End');
    await page.click('.pane.active [data-cmd="bookmark"]');
    await page.waitForSelector('.bookmark-dialog[open]');
    const proposed = await page.locator('.bookmark-dialog input[name="color"]:checked').getAttribute('value');
    assert.strictEqual(proposed, 'giallo', 'il colore meno usato');
    await page.click('.bookmark-dialog button[type="submit"]');
    await page.waitForSelector(`${ed} .cs-bookmark-point.bm-giallo`);
    await page.waitForFunction(() => document.querySelectorAll('#details .bookmark-list li').length === 2, null, { timeout: 10000 });
    let b = await saved();
    const point = b[1].content.find((s) => s.type === 'segnalibro');
    assert.ok(point && point.colore === 'giallo' && !point.titolo, JSON.stringify(b[1]));
    const mark = b[0].content.find((s) => s.marks)?.marks.find((m) => m.type === 'segnalibro');
    assert.deepStrictEqual({ ...mark, id: 'x' }, { type: 'segnalibro', id: 'x', colore: 'rosa', titolo: 'La frana' });
    await page.screenshot({ path: path.join(SHOTS, '2-elenco.png') });
    log('punto sul cursore, giallo; salvati nel testo');

    // 3. Dall'elenco: si va al primo, si cambia colore, si toglie il punto.
    await page.click(`${ed} p:nth-of-type(2)`);
    await page.click('#details .bookmark-list li.bm-rosa a');
    await page.waitForFunction((ed) => window.getSelection().toString() === 'notte', ed);
    await page.hover('#details .bookmark-list li.bm-rosa');
    await page.click('#details .bookmark-list li.bm-rosa [data-bookmark-edit]');
    await page.waitForSelector('.bookmark-dialog[open]');
    assert.strictEqual(await page.inputValue('.bookmark-dialog input[name="title"]'), 'La frana');
    await page.click('.bookmark-dialog .bm-swatch.bm-verde');
    await page.click('.bookmark-dialog button[type="submit"]');
    await page.waitForSelector(`${ed} .cs-bookmark.bm-verde`);
    await page.waitForSelector('#details .bookmark-list li.bm-verde', { timeout: 10000 });
    await page.hover('#details .bookmark-list li.bm-giallo');
    await page.click('#details .bookmark-list li.bm-giallo [data-bookmark-remove]');
    await page.waitForFunction((ed) => !document.querySelector(`${ed} .cs-bookmark-point`), ed);
    await page.waitForFunction(() => document.querySelectorAll('#details .bookmark-list li').length === 1, null, { timeout: 10000 });
    log('dall\'elenco: vai, cambia colore, togli');

    // 4. Dopo aver ricaricato, il segnalibro resta; il testo è intatto.
    await page.waitForFunction(async ([space, id]) => {
      const o = (await (await fetch(`/api/spaces/${space}/objects/${id}`)).json()).object;
      return !JSON.stringify(o.body[1]).includes('segnalibro');
    }, [space, id], { timeout: 10000 });
    await page.reload();
    await page.waitForSelector(`${ed} .cs-bookmark.bm-verde:text-is("notte")`);
    await page.waitForSelector('#details .bookmark-list li.bm-verde:has-text("La frana")');
    b = await saved();
    assert.strictEqual(b.map((x) => x.content.map((s) => s.text || '').join('')).join('|'), 'Il ghiaione si mosse di notte, senza rumore.|Poi tutti uscirono dal rifugio.');
    log('dopo il ricaricamento c\'è ancora');

    // 5. Legame tra segnalibri: da B (segnalibro «Pietra», subito, senza attendere il salvataggio)
    //    ad A (segnalibro «La frana»), relazione libera «cita».
    const idB = await page.evaluate(async ([space]) => {
      const body = [{ id: crypto.randomUUID(), type: 'paragraph', content: [{ text: 'La pietra cadde sul sentiero.' }] }];
      const r = await fetch(`/api/spaces/${space}/objects`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'capitolo', fields: { titolo: 'Il sentiero' }, body }) });
      return (await r.json()).object.id;
    }, [space]);
    await page.reload();
    await page.click(`.row[data-open="${idB}"]`);
    await page.waitForSelector(`${ed}:has-text("pietra")`);
    const boxB = await page.evaluate((ed) => {
      const p = document.querySelector(`${ed} p`);
      const node = p.firstChild; const i = node.textContent.indexOf('pietra');
      const r = document.createRange(); r.setStart(node, i); r.setEnd(node, i + 6);
      const b = r.getBoundingClientRect(); return { x: b.x + b.width / 2, y: b.y + b.height / 2 };
    }, ed);
    await page.mouse.dblclick(boxB.x, boxB.y);
    await page.click('.pane.active [data-cmd="bookmark"]');
    await page.waitForSelector('.bookmark-dialog[open]');
    await page.fill('.bookmark-dialog input[name="title"]', 'Pietra');
    await page.click('.bookmark-dialog button[type="submit"]');
    await page.waitForSelector('#details .bookmark-list li:has-text("Pietra")', { timeout: 10000 });
    // Una modifica ancora in sospeso (il salvataggio parte dopo 600 ms): «Collega…» la salva
    // prima di aprire il dialogo (`settle`), non dopo.
    let opsPrima = 0; let opsAlDialogo = -1;
    await page.route('**/api/spaces/*/ops', (route) => { opsPrima += 1; route.continue(); });
    await page.click(`${ed} p`);
    await page.keyboard.press('End');
    await page.keyboard.type(' Ancora.');
    await page.hover('#details .bookmark-list li');
    await page.click('#details .bookmark-list li [data-bookmark-link]');
    await page.waitForSelector('.bm-link-dialog[open]');
    opsAlDialogo = opsPrima;
    assert.ok(opsAlDialogo >= 1, 'il testo in sospeso va salvato prima del dialogo');
    assert.ok((await page.evaluate(async ([space, id]) => JSON.stringify((await (await fetch(`/api/spaces/${space}/objects/${id}`)).json()).object.body), [space, idB])).includes('Ancora.'));
    await page.unroute('**/api/spaces/*/ops');
    await page.selectOption('.bm-link-dialog select[name="relation"]', '__free');
    await page.fill('.bm-link-dialog input[name="free"]', 'cita');
    await page.fill('.bm-link-dialog .rel-search', 'La frana');
    await page.click('.bm-link-dialog .bm-link-results li[data-id]');
    await page.waitForFunction(() => document.querySelectorAll('.bm-link-dialog select[name="altro"] option').length > 1);
    await page.selectOption('.bm-link-dialog select[name="altro"]', { label: 'La frana' });
    await page.screenshot({ path: path.join(SHOTS, '5-collega.png') });
    await page.click('.bm-link-dialog button[type="submit"]');
    await page.waitForSelector('#details .bm-links .bm-ref:has-text("La frana")', { timeout: 10000 });
    await page.waitForSelector('#details .rel-item .bm-ref:has-text("Pietra")');
    await page.screenshot({ path: path.join(SHOTS, '5-legato.png') });
    log('legame creato da B ad A');

    // 6. Il clic sul § apre A con il testo del segnalibro selezionato.
    await page.click('#details .bm-links .bm-ref:has-text("La frana")');
    await page.waitForFunction((ed) => document.querySelector(ed) && window.getSelection().toString() === 'notte', ed, { timeout: 10000 });
    await page.waitForSelector('#details .rel-item .bm-ref:has-text("La frana")');
    log('salto da B al segnalibro di A');

    // 7. In A, lato entrante: la voce di B con il suo §. Tolto «La frana» da A, in B «segnalibro mancante».
    await page.waitForSelector('#details .rel-item:has-text("Il sentiero") .bm-ref:has-text("Pietra")');
    await page.hover('#details .bookmark-list li');
    await page.click('#details .bookmark-list li [data-bookmark-remove]');
    await page.waitForFunction((ed) => !document.querySelector(`${ed} .cs-bookmark`), ed);
    await page.waitForFunction(async ([space, id]) => {
      const o = (await (await fetch(`/api/spaces/${space}/objects/${id}`)).json()).object;
      return !JSON.stringify(o.body).includes('segnalibro');
    }, [space, id], { timeout: 10000 });
    await page.click(`.row[data-open="${idB}"]`);
    await page.waitForSelector(`${ed}:has-text("pietra")`);
    await page.waitForSelector('#details .bm-links:has-text("segnalibro mancante")', { timeout: 10000 });
    log('segnalibro tolto da A: in B «segnalibro mancante»');

    // 8. La × toglie il legame.
    await page.hover('#details .rel-item');
    await page.click('#details .rel-item .rel-remove button');
    await page.waitForFunction(() => !document.querySelector('#details .bm-links li'), null, { timeout: 10000 });
    log('legame tolto');

    // 8b. «Collega…» confermato senza cambiare la relazione: «collegamento», simmetrico; nel
    //     pannello di tutte e due i testi la sezione «Collegamenti» con l'altro (e il § di chi parte).
    await page.hover('#details .bookmark-list li');
    await page.click('#details .bookmark-list li [data-bookmark-link]');
    await page.waitForSelector('.bm-link-dialog[open]');
    assert.strictEqual(await page.inputValue('.bm-link-dialog select[name="relation"]'), 'collegamento|sym', 'preselezionato «collegamento»');
    await page.fill('.bm-link-dialog .rel-search', 'La frana');
    await page.click('.bm-link-dialog .bm-link-results li[data-id]');
    await page.click('.bm-link-dialog button[type="submit"]');
    await page.waitForSelector('#details .rel-section:has-text("Collegamenti") .rel-item:has-text("La frana")', { timeout: 10000 });
    await page.click(`.row[data-open="${id}"]`);
    await page.waitForSelector('#details .rel-section:has-text("Collegamenti") .rel-item:has-text("Il sentiero") .bm-ref:has-text("Pietra")', { timeout: 10000 });
    log('collegamento predefinito visto da tutti e due i lati');
    await page.click(`.row[data-open="${idB}"]`);
    await page.waitForSelector('#details .rel-section:has-text("Collegamenti") .rel-item');
    await page.hover('#details .rel-section:has-text("Collegamenti") .rel-item');
    await page.click('#details .rel-section:has-text("Collegamenti") .rel-item .rel-remove button');
    await page.waitForFunction(() => !document.querySelector('#details .rel-section .rel-item'), null, { timeout: 10000 });

    // 9. Errore del server: il segnalibro di arrivo sparisce (da un'altra scheda) mentre il
    //    dialogo è aperto; confermando, l'utente vede il messaggio del server.
    await page.click(`.row[data-open="${id}"]`);
    await page.waitForSelector(`${ed}:has-text("ghiaione")`);
    const boxA = await page.evaluate((ed) => {
      const node = document.querySelector(`${ed} p`).firstChild; const i = node.textContent.indexOf('rumore');
      const r = document.createRange(); r.setStart(node, i); r.setEnd(node, i + 6);
      const b = r.getBoundingClientRect(); return { x: b.x + b.width / 2, y: b.y + b.height / 2 };
    }, ed);
    await page.mouse.dblclick(boxA.x, boxA.y);
    await page.click('.pane.active [data-cmd="bookmark"]');
    await page.waitForSelector('.bookmark-dialog[open]');
    await page.fill('.bookmark-dialog input[name="title"]', 'Effimero');
    await page.click('.bookmark-dialog button[type="submit"]');
    await page.waitForSelector('#details .bookmark-list li:has-text("Effimero")', { timeout: 10000 });
    // La scheda di A si chiude (così questa pagina non la rimette a posto con un suo salvataggio).
    await page.click('.pane.active .tab:has-text("La frana") .tab-close');
    await page.click(`.row[data-open="${idB}"]`);
    await page.waitForSelector(`${ed}:has-text("pietra")`);
    await page.hover('#details .bookmark-list li');
    await page.click('#details .bookmark-list li [data-bookmark-link]');
    await page.waitForSelector('.bm-link-dialog[open]');
    await page.selectOption('.bm-link-dialog select[name="relation"]', '__free');
    await page.fill('.bm-link-dialog input[name="free"]', 'cita');
    await page.fill('.bm-link-dialog .rel-search', 'La frana');
    await page.click('.bm-link-dialog .bm-link-results li[data-id]');
    await page.waitForFunction(() => document.querySelectorAll('.bm-link-dialog select[name="altro"] option').length > 1);
    await page.selectOption('.bm-link-dialog select[name="altro"]', { label: 'Effimero' });
    // Da un'altra scheda si toglie il segnalibro «Effimero» da A (e si aspetta il salvataggio).
    const page2 = await (await browser.newContext({ viewport: { width: 1400, height: 900 } })).newPage();
    await page2.goto(`http://127.0.0.1:${PORT}/?token=t`); await page2.goto(`http://127.0.0.1:${PORT}/s/${space}`);
    await page2.click(`.row[data-open="${id}"]`);
    await page2.waitForSelector(`${ed}:has-text("ghiaione")`);
    await page2.hover('#details .bookmark-list li');
    await page2.click('#details .bookmark-list li [data-bookmark-remove]');
    await page2.waitForFunction(async ([space, id]) => {
      const o = (await (await fetch(`/api/spaces/${space}/objects/${id}`)).json()).object;
      return !JSON.stringify(o.body).includes('Effimero');
    }, [space, id], { timeout: 10000 });
    await sleep(1500); // il tempo che la scheda di A si assesti
    await page2.close();
    await page.click('.bm-link-dialog button[type="submit"]');
    await page.waitForSelector('.toast-error:has-text("non è nel testo")', { timeout: 10000 });
    await page.screenshot({ path: path.join(SHOTS, '9-errore.png') });
    assert.strictEqual(await page.locator('#details .bm-links li').count(), 0, 'nessun legame creato');
    log('errore del server mostrato, nessun legame');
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
