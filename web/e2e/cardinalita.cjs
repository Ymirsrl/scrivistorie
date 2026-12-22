// Prova nel browser delle relazioni dell'utente: creazione dal dialogo "Tipi e campi"
// (anche simmetrica), posto unico con Cambia (sostituzione senza domande), conferma quando
// cambia il file di un altro elemento (Annulla e Sostituisci), allargamento e archiviazione,
// file dello schema scritto a mano e ricaricato da solo.
// Uso: node web/e2e/cardinalita.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'cardinalita-data'); const PORT = 47998;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);
const userSpace = () => fs.readdirSync(path.join(DATA, 'spaces'))
  .find((d) => !/"kind": "trash"/.test(fs.readFileSync(path.join(DATA, 'spaces', d, 'space.json'), 'utf8')));
const RELS = path.join(DATA, 'schema', 'users', '00000000-0000-0000-0000-000000000000', 'relations');

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1300, height: 950 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const ed = '#schema-editor';
  const row = (t) => page.locator('.tree .row', { has: page.locator(`.title:text-is("${t}")`) });
  const fileOf = (title) => {
    const dir = path.join(DATA, 'spaces', userSpace(), 'objects');
    return fs.readdirSync(dir).filter((f) => f.endsWith('.json') && !f.startsWith('.'))
      .map((f) => JSON.parse(fs.readFileSync(path.join(dir, f)))).find((o) => o.fields.nome === title);
  };
  const idOf = (t) => fileOf(t).id;
  const create = async (title) => {
    const r = page.locator('.space-row').first(); await r.hover(); await r.locator('.add-child').click();
    await page.selectOption('#new-object-dialog select[name=type]', 'personaggio');
    await page.fill('#new-object-dialog input[name=title]', title); await page.click('#new-object-dialog button[type=submit]');
    await page.waitForSelector(`.tab.active .tab-title:text("${title}")`);
  };
  const open = async (title) => { await row(title).click(); await page.waitForSelector(`#details [data-field] input[value="${title}"]`); };
  const section = (rel, side) => page.locator(`#details .rel-section[data-rel="${rel}"][data-side="${side}"]`);
  const items = (rel, side) => section(rel, side).locator('.rel-item > a').allTextContents();
  const linkVia = async (rel, side, query, pick, button) => {
    const sec = section(rel, side);
    await sec.locator(':scope > summary, .rel-more > summary').first().click();
    const form = sec.locator('form.rel-link');
    await form.locator('.rel-search').type(query);
    await form.locator(`.rel-results li[data-id]:has-text("${pick}")`).click();
    await form.locator(`button[type=submit]:has-text("${button}")`).click();
  };
  const openSchema = async () => {
    await page.click('.menu-brand .menu-button'); await page.click('.menu-brand [data-action="schema"]');
    await page.waitForSelector(`${ed} .schema-rel-list`);
  };
  const closeSchema = () => page.click('#schema-dialog .dialog-title-row button');
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'S'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);

    // Relazioni nel dialogo: quelle del nucleo con il lucchetto, l'albero segnato.
    await openSchema();
    const rels = await page.$$eval(`${ed} .schema-rel-link`, (l) => l.map((a) => a.textContent.replace(/\s+/g, ' ').trim()));
    log('relazioni:', rels.join(' | '));
    assert.ok(rels.includes('Personaggi 🔒') && rels.some((r) => r.startsWith('Capitoli di Libro albero')));
    await page.click(`${ed} .schema-rel-link[data-rel="personaggi"]`);
    await page.waitForSelector(`${ed} .schema-head h3:text("Personaggi")`);
    assert.match(await page.textContent(`${ed} .schema-rel-summary`), /Appare in/);
    assert.strictEqual(await page.locator(`${ed} .schema-type-form`).count(), 0);

    // Madre: da personaggio a personaggio, una sola per personaggio.
    await page.click(`${ed} button:text("+ Nuova relazione")`);
    await page.waitForSelector(`${ed} .schema-new-relation`);
    const f = `${ed} .schema-new-relation`;
    await page.fill(`${f} input[name=label]`, 'Madre');
    await page.fill(`${f} input[name=inverse_label]`, 'Figli');
    await page.check(`${f} fieldset:has(legend:text-matches("^Da")) input[value=personaggio]`);
    await page.check(`${f} fieldset:has(legend:text-matches("^A ")) input[value=personaggio]`);
    await page.selectOption(`${f} select[name=cardinality]`, 'one');
    await page.click(`${f} button[type=submit]`);
    await page.waitForSelector(`${ed} .schema-head h3:text("Madre")`);
    assert.match(await page.textContent(`${ed} .schema-rel-summary`), /ognuno ne collega uno solo; ognuno è collegato da molti/);
    const files = fs.readdirSync(RELS);
    assert.strictEqual(files.length, 1);
    assert.strictEqual(JSON.parse(fs.readFileSync(path.join(RELS, files[0]))).cardinality, 'one');
    // Coniuge, simmetrica: il nome inverso e i tipi di arrivo spariscono.
    await page.click(`${ed} button:text("+ Nuova relazione")`);
    await page.fill(`${f} input[name=label]`, 'Coniuge');
    await page.check(`${f} .schema-symmetric`);
    assert.ok(await page.locator(`${f} input[name=inverse_label]`).isHidden());
    await page.check(`${f} fieldset:has(legend:text-matches("^Da")) input[value=personaggio]`);
    await page.selectOption(`${f} select[name=cardinality]`, 'one');
    await page.click(`${f} button[type=submit]`);
    await page.waitForSelector(`${ed} .schema-head h3:text("Coniuge")`);
    assert.match(await page.textContent(`${ed} .schema-rel-summary`), /simmetrica/);
    await closeSchema();

    await create('Anna'); await create('Lucia'); await create('Rosa');
    // A. Dal pannello di Anna: Madre è un posto solo; Cambia sostituisce senza domande.
    await open('Anna');
    await linkVia('madre', 'out', 'Luc', 'Lucia', 'Collega');
    await page.waitForSelector('#details .rel-section[data-rel="madre"][data-side="out"] .rel-item a:text("Lucia")');
    assert.strictEqual(await section('madre', 'out').locator('.rel-more > summary').textContent(), 'Cambia');
    await linkVia('madre', 'out', 'Ros', 'Rosa', 'Cambia');
    await page.waitForSelector('#details .rel-section[data-rel="madre"][data-side="out"] .rel-item a:text("Rosa")');
    assert.deepStrictEqual(fileOf('Anna').rel.madre, [idOf('Rosa')]);

    // B. Dal pannello di Lucia ("Figli"): cambierebbe il file di Anna, quindi si chiede.
    await open('Lucia');
    await linkVia('madre', 'in', 'Ann', 'Anna', 'Collega');
    await page.waitForSelector('#details .rel-confirm');
    const question = await page.textContent('#details .rel-confirm');
    log('domanda:', question.replace(/\s+/g, ' ').trim());
    assert.match(question, /Anna: «Madre» passa da Rosa a Lucia/);
    assert.deepStrictEqual(fileOf('Anna').rel.madre, [idOf('Rosa')], 'prima della conferma non cambia niente');
    await page.screenshot({ path: path.join(SP, 'cardinalita.png') });
    await page.click('#details .rel-confirm button:text("Annulla")');
    await page.waitForFunction(() => !document.querySelector('#details .rel-confirm'));
    assert.deepStrictEqual(fileOf('Anna').rel.madre, [idOf('Rosa')]);
    await linkVia('madre', 'in', 'Ann', 'Anna', 'Collega');
    await page.click('#details .rel-confirm button:text("Sostituisci")');
    await page.waitForSelector('#details .rel-section[data-rel="madre"][data-side="in"] .rel-item a:text("Anna")');
    assert.deepStrictEqual(fileOf('Anna').rel.madre, [idOf('Lucia')]);

    // Allargare e archiviare dal dialogo.
    await openSchema();
    await page.click(`${ed} .schema-rel-link[data-rel="madre"]`);
    await page.click(`${ed} button:text("Ammetti più collegamenti")`);
    await page.waitForFunction(() => /ognuno ne collega molti/.test(document.querySelector('#schema-editor .schema-rel-summary').textContent));
    await page.click(`${ed} button:text("Archivia la relazione")`);
    await page.waitForSelector(`${ed} .schema-rel-link.deprecated[data-rel="madre"]`);
    await closeSchema();
    await open('Rosa');
    await page.waitForFunction(() => !document.querySelector('#details .rel-section[data-rel="madre"]'));
    await open('Anna');
    assert.match(await section('madre', 'out').locator('.rel-warning').textContent(), /archiviata/);

    // Un file di relazione scritto a mano: lo schema si ricarica e il pannello lo propone.
    const id = '01a1b7ff-0000-7000-8000-00000000abcd';
    fs.writeFileSync(path.join(RELS, `${id}.json`), JSON.stringify({ format: 1, id, key: 'rivale', label: 'Rivale', inverse_label: 'Rivale di', from: ['personaggio'], to: ['personaggio'] }));
    await page.waitForSelector('#details .rel-section-empty[data-rel="rivale"]', { timeout: 10000 });
    log('relazione scritta a mano: compare nel pannello');

    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error('ERRORE', e.message, errs); process.exitCode = 1;
    await page.screenshot({ path: path.join(SP, 'cardinalita.png') });
  } finally { await browser.close(); srv.kill(); }
})();
