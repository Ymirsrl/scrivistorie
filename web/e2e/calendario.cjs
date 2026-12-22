// Prova nel browser di calendari, date della storia e viste per campo:
// 1. calendari: il fondamentale dello spazio con dentro quello degli Elfi (che comincia
//    nell'anno 1000), e il fondamentale di un progetto;
// 2. una scena con la data nel campo «Quando», scritta nei dettagli;
// 3. un paragrafo di un'altra scena con la data dal pulsante 📅 (nel calendario degli Elfi):
//    il segno a margine; poi la data di un elemento intero, nel progetto (calendario di Marte);
// 4. la linea del tempo: le voci in ordine, titolo e prime due righe, le date lette nel
//    calendario scelto; doppio clic apre il testo; la linea del tempo del progetto;
// 5. la tabella delle scene (Tipi → ▦) con la colonna «Quando», ordinata cliccando l'intestazione;
// 6. il raggruppamento per opzione nella vista Tipi;
// 7. l'attributo «Ruolo» del personaggio nella scena.
// Uso: node web/e2e/calendario.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'calendario-data'); const PORT = 48163;
const SHOTS = path.join(SP, 'calendario-shots');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  fs.mkdirSync(SHOTS, { recursive: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const api = (method, url, body) => page.evaluate(async ([method, url, body]) => {
    const r = await fetch(url, { method, headers: body ? { 'content-type': 'application/json' } : {}, body: body ? JSON.stringify(body) : undefined });
    const t = await r.text();
    return { status: r.status, body: t ? JSON.parse(t) : null };
  }, [method, url, body]);
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'Le cronache'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const space = page.url().split('/s/')[1];
    const create = async (type, fields, texts, parent) => {
      const body = texts ? texts.map((t) => ({ id: crypto.randomUUID(), type: 'paragraph', content: [{ text: t }] })) : undefined;
      const r = await api('POST', `/api/spaces/${space}/objects`, { type, fields, body, parent });
      assert.strictEqual(r.status, 201, JSON.stringify(r.body));
      return r.body.object;
    };

    // 1. I calendari.
    // In cima allo spazio il fondamentale della Terra, con dentro quello degli Elfi; un
    // progetto con il suo calendario fondamentale.
    const terra = await create('calendario', { nome: 'Calendario della Terra', ultimo_anno: 10000 });
    const elfi = await create('calendario', { nome: 'Calendario degli Elfi', mesi: 'Brina 100\nFoglia 100', ere: 'Era del Sole 1', inizio: 1000, fine: 3000 }, null, terra.id);
    const progetto = await create('progetto', { titolo: 'Condizionati' });
    const marte = await create('calendario', { nome: 'Calendario di Marte', mesi: 'Sol 668' }, null, progetto.id);
    const atterraggio = await create('scena', { titolo: 'Atterraggio' }, ['Polvere rossa ovunque.'], progetto.id);
    const porto = await create('scena', { titolo: 'Il porto' }, ['Le navi partivano all\'alba.', 'Il vento era forte.', 'Una terza riga che non si vede.']);
    const bosco = await create('scena', { titolo: 'Il bosco' }, ['Gli elfi cantavano.', 'La luna era alta sul fiume.']);
    const anna = await create('personaggio', { nome: 'Anna' });
    await page.reload();
    log('calendari e scene creati');

    // 2. «Quando» nei dettagli della scena: scritto all'italiana, letto con il calendario.
    await page.locator('.row:has(.title:text-is("Il porto"))').click();
    await page.waitForSelector('.tab.active .tab-title:text("Il porto")');
    const quando = page.locator('#details form.field-story_date');
    await quando.waitFor();
    await quando.locator('input[name=value]').fill('1 gennaio 1000');
    await quando.locator('input[name=value]').press('Enter');
    let o;
    for (let i = 0; i < 40; i += 1) {
      o = (await api('GET', `/api/spaces/${space}/objects/${porto.id}`)).body.object;
      if (o.fields.quando) break;
      await sleep(100);
    }
    assert.deepStrictEqual(o.fields.quando, { calendario: terra.id, anno: 1000, mese: 1, giorno: 1 });
    // Una data che il calendario non ha: errore, il valore resta quello di prima.
    await sleep(800); // il pannello si ridisegna dopo il salvataggio
    await quando.locator('input[name=value]').fill('31 febbraio 1000');
    await quando.locator('input[name=value]').press('Enter');
    await page.waitForSelector('.toast:has-text("febbraio")');
    log('campo «Quando» con il calendario fondamentale');

    // 3. 📅 su un paragrafo del bosco, nel calendario degli Elfi.
    await page.locator('.row:has(.title:text-is("Il bosco"))').click();
    await page.waitForSelector('.tab.active .tab-title:text("Il bosco")');
    await page.locator('.pane.active .cs-editor p:has-text("Gli elfi cantavano")').click();
    await page.click('.pane.active .toolbar [data-cmd="date"]');
    const dlg = page.locator('dialog.story-date-dialog');
    await dlg.waitFor();
    await dlg.locator('select[name=calendario]').selectOption(elfi.id);
    await dlg.locator('input[name=testo]').fill('3 Foglia 5 dell\'Era del Sole');
    await dlg.locator('button[type=submit]').click();
    await page.waitForSelector('.pane.active .cs-editor p.cs-dated');
    assert.strictEqual(await page.locator('.pane.active .cs-editor p.cs-dated').getAttribute('data-story-date'), '3 Foglia 5 (Era del Sole)');
    await page.screenshot({ path: path.join(SHOTS, '1-paragrafo.png') });
    log('data del paragrafo dal pulsante 📅');

    // 3b. 📅 per l'elemento intero, nel progetto: il calendario è quello di Marte.
    await page.locator('.row:has(.title:text-is("Condizionati")) button.twisty').click();
    await page.locator('.row:has(.title:text-is("Atterraggio"))').click();
    await page.waitForSelector('.tab.active .tab-title:text("Atterraggio")');
    await page.locator('.pane.active .cs-editor p:has-text("Polvere rossa")').click();
    await page.click('.pane.active .toolbar [data-cmd="date"]');
    await dlg.waitFor();
    assert.strictEqual(await dlg.locator('select[name=calendario]').inputValue(), marte.id, 'il calendario del progetto per primo');
    await dlg.locator('input[name=di][value=object]').check();
    await dlg.locator('input[name=testo]').fill('12 Sol 3');
    await dlg.locator('button[type=submit]').click();
    await dlg.waitFor({ state: 'detached' });
    o = (await api('GET', `/api/spaces/${space}/objects/${atterraggio.id}`)).body.object;
    assert.deepStrictEqual(o.fields.quando, { calendario: marte.id, anno: 3, mese: 1, giorno: 12 });
    assert.strictEqual(await page.locator('.pane.active .cs-editor p.cs-dated').count(), 0, 'nessun paragrafo datato');
    await page.waitForFunction(() => document.querySelector('#details form.field-story_date input[name=value]')?.value === '12 Sol 3');
    await page.screenshot({ path: path.join(SHOTS, '1b-elemento.png') });
    log('data dell\'elemento intero, con il calendario del suo progetto');

    // 4. La linea del tempo.
    await page.click('.menu-button:text("Vista")');
    await page.click('[data-action="timeline"]');
    await page.waitForSelector('.timeline-item');
    const items = () => page.$$eval('.timeline-item', (els) => els.map((e) => ({
      title: e.querySelector('.timeline-title').textContent,
      date: e.querySelector('.timeline-date').firstChild.textContent,
      excerpt: e.querySelector('.timeline-excerpt')?.textContent,
    })));
    let list = await items();
    assert.deepStrictEqual(list.map((i) => i.title), ['Il porto', 'Il bosco']);
    assert.strictEqual(list[0].excerpt, 'Le navi partivano all\'alba.\nIl vento era forte.');
    assert.strictEqual(list[1].date, '22 giugno 1002', 'nel calendario fondamentale');
    assert.ok(await page.locator('.timeline-item.is-paragraph .timeline-own:text("3 Foglia 5 (Era del Sole)")').count());
    await page.screenshot({ path: path.join(SHOTS, '2-linea.png') });
    // La linea parallela degli Elfi, con le loro date; la data del bosco è scritta lì.
    assert.strictEqual(await page.locator('.timeline-head-track').textContent(), 'Calendario degli Elfi');
    const track = () => page.$$eval('.timeline-item', (els) => els.map((e) => ({
      text: e.querySelector('.timeline-track .timeline-track-text')?.textContent || '',
      own: e.querySelector('.timeline-track')?.classList.contains('is-own'),
    })));
    let par = await track();
    assert.deepStrictEqual(par[1], { text: '3 Foglia 5 (Era del Sole)', own: true });
    assert.strictEqual(par[0].text, '1 Brina 1 (Era del Sole)', 'il primo giorno degli Elfi');
    assert.ok(await page.locator('.timeline-mark.is-start:has-text("inizia «Calendario degli Elfi»")').count());
    await page.screenshot({ path: path.join(SHOTS, '3-linea-elfi.png') });
    // La linea parallela si nasconde.
    await page.locator('.timeline-tracks label:has-text("Calendario degli Elfi") input').uncheck();
    await page.waitForFunction(() => !document.querySelector('.timeline-track'));
    assert.ok(await page.locator('.timeline-item.is-other .timeline-own:text("3 Foglia 5 (Era del Sole) (Calendario degli Elfi)")').count());
    await page.locator('.timeline-tracks label:has-text("Calendario degli Elfi") input').check();
    await page.waitForSelector('.timeline-track');
    await page.locator('.timeline-item').first().dblclick();
    await page.waitForSelector('.tab.active .tab-title:text("Il porto")');
    // La linea del tempo del progetto: solo ciò che sta sul calendario di Marte.
    await page.locator('.timeline-family').selectOption(marte.id);
    await page.waitForFunction(() => document.querySelector('.timeline-item .timeline-title')?.textContent === 'Atterraggio');
    list = await items();
    assert.deepStrictEqual(list.map((i) => [i.title, i.date]), [['Atterraggio', '12 Sol 3']]);
    await page.screenshot({ path: path.join(SHOTS, '3b-linea-progetto.png') });
    log('linea del tempo con la linea parallela degli Elfi; doppio clic apre la scena');

    // 5. La tabella delle scene.
    await page.click('.view-tabs [data-view="types"]');
    await page.waitForSelector('#types .type-group[data-type="scena"]');
    await page.click('#types .type-group[data-type="scena"] [data-action="type-table"]');
    await page.waitForSelector('table.type-table');
    const heads = await page.$$eval('table.type-table th', (t) => t.map((x) => x.textContent.trim()));
    assert.ok(heads.includes('Quando'), heads.join(','));
    const order = () => page.$$eval('table.type-table tbody tr td.col-title', (t) => t.map((x) => x.textContent));
    assert.deepStrictEqual(await order(), ['Atterraggio', 'Il bosco', 'Il porto'], 'per titolo');
    // Il bosco non ha «Quando» (la sua data è di un paragrafo): i vuoti in fondo. Le date di
    // calendari fondamentali diversi non si confrontano: prima quelle dello spazio.
    await page.click('table.type-table th button:has-text("Quando")');
    assert.deepStrictEqual(await order(), ['Il porto', 'Atterraggio', 'Il bosco']);
    await page.click('table.type-table th button:has-text("Quando")');
    assert.deepStrictEqual(await order(), ['Il bosco', 'Atterraggio', 'Il porto'], 'al contrario');
    await page.fill('.table-find', 'porto');
    assert.deepStrictEqual(await order(), ['Il porto']);
    await page.screenshot({ path: path.join(SHOTS, '4-tabella.png') });
    log('tabella delle scene, ordinata e filtrata');

    // 6. Raggruppare per opzione: un campo «Stato» per le scene.
    let r = await api('POST', '/api/schema/types/scena/fields', { label: 'Stato', kind: 'select', options: ['Bozza', 'Finita'] });
    assert.strictEqual(r.status, 200, JSON.stringify(r.body));
    r = await api('POST', `/api/spaces/${space}/ops`, { object: porto.id, ops: [{ op: 'set_field', field: 'stato', value: 'finita' }] });
    assert.ok(r.status < 300, JSON.stringify(r.body));
    await page.click('.view-tabs [data-view="tree"]');
    await page.click('.view-tabs [data-view="types"]');
    await page.waitForSelector('#types .type-group[data-type="scena"] .type-group-by');
    await page.selectOption('#types .type-group[data-type="scena"] .type-group-by', 'stato');
    const groups = await page.$$eval('#types .type-group[data-type="scena"] li', (els) => els.map((e) => e.className === 'type-subgroup' ? `[${e.textContent.trim()}]` : e.textContent.trim()));
    assert.deepStrictEqual(groups.slice(0, 3), ['[Finita 1]', 'Il porto', '[senza valore 2]']);
    assert.deepStrictEqual(groups.slice(3).sort(), ['Atterraggio', 'Il bosco']);
    log('vista Tipi raggruppata per stato');

    // 7. Ruolo del personaggio nella scena.
    r = await api('POST', `/api/spaces/${space}/link`, { owner: porto.id, rel: 'personaggi', target: anna.id });
    assert.strictEqual(r.status, 204, JSON.stringify(r.body));
    await page.click('.view-tabs [data-view="tree"]');
    await page.locator('.row:has(.title:text-is("Il porto"))').click();
    await page.waitForSelector('#details .rel-section[data-rel="personaggi"] .rel-attr select');
    // Il pannello si ridisegna appena dopo il collegamento (evento dal server): si aspetta
    // che sia fermo, come farebbe chi lo usa.
    await sleep(800);
    await page.selectOption('#details .rel-section[data-rel="personaggi"] .rel-attr select', 'protagonista');
    for (let i = 0; i < 40; i += 1) {
      o = (await api('GET', `/api/spaces/${space}/objects/${porto.id}`)).body.object;
      if (o.rel.personaggi[0].attrs) break;
      await sleep(100);
    }
    assert.deepStrictEqual(o.rel.personaggi, [{ id: anna.id, attrs: { ruolo: 'protagonista' } }]);
    // Visto da Anna: «Appare in» Il porto, come protagonista.
    await page.locator('.row:has(.title:text-is("Anna"))').click();
    await page.waitForSelector('#details .rel-section[data-rel="personaggi"][data-side="in"] .rel-attr select');
    assert.strictEqual(await page.inputValue('#details .rel-section[data-rel="personaggi"][data-side="in"] .rel-attr select'), 'protagonista');
    await page.screenshot({ path: path.join(SHOTS, '5-ruolo.png') });
    log('ruolo del personaggio nella scena, dai due lati');

    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.log('ERRORE', e.message, errs);
    await page.screenshot({ path: path.join(SHOTS, 'errore.png') }).catch(() => {});
    process.exitCode = 1;
  } finally {
    await browser.close();
    srv.kill();
  }
})();
