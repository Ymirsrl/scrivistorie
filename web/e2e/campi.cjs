// Prova nel browser dei campi tipizzati (fase 6.2): uno schema utente scritto su disco estende
// "personaggio" con campi di ogni genere; nel pannello ogni campo ha il suo controllo, i valori
// si scrivono nella forma canonica, un valore non valido già nel file si segnala, un valore
// sbagliato si rifiuta con un messaggio, i campi liberi stanno in "Altri campi".
// Uso: node web/e2e/campi.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'campi-data'); const PORT = 47998;
const userSpace = (data) => fs.readdirSync(path.join(data, 'spaces'))
  .find((d) => !/"kind": "trash"/.test(fs.readFileSync(path.join(data, 'spaces', d, 'space.json'), 'utf8')));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);
const id = (n) => `01a1d000-0000-7000-8000-${String(n).padStart(12, '0')}`;
const start = () => spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], { stdio: 'ignore' });

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  let srv = start(); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1300, height: 900 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const anna = () => {
    const dir = path.join(DATA, 'spaces', userSpace(DATA), 'objects');
    return fs.readdirSync(dir).filter((f) => f.endsWith('.json') && !f.startsWith('.')).map((f) => JSON.parse(fs.readFileSync(path.join(dir, f)))).find((o) => o.fields.nome === 'Anna');
  };
  const field = (key) => page.locator(`#details form[data-field="${key}"]`);
  const waitField = async (key, pred, what) => {
    for (let i = 0; i < 40; i++) {
      const v = anna().fields[key];
      // Salvato: si lascia al pannello il tempo di ridisegnarsi prima del passo dopo.
      if (pred(v)) { await sleep(400); return v; }
      await sleep(150);
    }
    throw new Error(`${what}: ${JSON.stringify(anna().fields[key])}`);
  };
  try {
    // 1. Senza schema utente: un personaggio con un campo libero "eta" scritto come testo.
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'S'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const space = page.url().match(/\/s\/([0-9a-f-]+)/)[1];
    await page.evaluate(async (s) => {
      await fetch(`/api/spaces/${s}/objects`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, credentials: 'same-origin',
        body: JSON.stringify({ type: 'personaggio', fields: { nome: 'Anna', eta: 'tanti', umore: 'allegro' } }) });
    }, space);
    srv.kill(); await sleep(500);

    // 2. Lo schema utente: un'estensione di "personaggio" con un campo per genere.
    const dir = path.join(DATA, 'schema', 'users', '00000000-0000-0000-0000-000000000000', 'types');
    fs.mkdirSync(dir, { recursive: true });
    fs.writeFileSync(path.join(dir, `${id(1)}.json`), JSON.stringify({
      format: 1, id: id(1), extends: 'personaggio', fields: [
        { id: id(2), key: 'eta', label: 'Età', kind: 'number', decimals: 0, unit: 'anni', min: 0 },
        { id: id(3), key: 'nascita', label: 'Data di nascita', kind: 'date' },
        { id: id(4), key: 'ruolo', label: 'Ruolo', kind: 'select', options: [
          { id: id(5), key: 'protagonista', label: 'Protagonista' }, { id: id(6), key: 'comparsa', label: 'Comparsa' }] },
        { id: id(7), key: 'generi', label: 'Generi', kind: 'multi_select', options: [
          { id: id(8), key: 'giallo', label: 'Giallo' }, { id: id(9), key: 'storico', label: 'Storico' }] },
        { id: id(10), key: 'temi', label: 'Temi', kind: 'tags' },
        { id: id(11), key: 'vivo', label: 'Vivo', kind: 'boolean' },
        { id: id(12), key: 'sito', label: 'Sito', kind: 'url' },
        { id: id(13), key: 'descrizione', label: 'Descrizione', kind: 'long_text' },
      ] }));
    srv = start(); await sleep(1000);
    await page.goto(`http://127.0.0.1:${PORT}/s/${space}?token=t`);
    await page.locator('.row[data-open]', { hasText: 'Anna' }).first().click();
    await page.waitForSelector('#details form[data-field="nascita"]');
    errs.length = 0; // gli errori della pagina di prima, rimasta senza server durante il riavvio

    // Controlli secondo il genere; il valore vecchio "tanti" segnalato; "umore" negli altri campi.
    const labels = await page.$$eval('#details form.field[data-field] > label', (l) => l.map((x) => x.textContent.trim()));
    log('campi:', labels.join(', '));
    assert.deepStrictEqual(labels.slice(0, 11), ['Nome', 'Autore', 'Ritratto', 'Quando', 'Età', 'Data di nascita', 'Ruolo', 'Generi', 'Temi', 'Vivo', 'Sito']);
    assert.ok(await field('eta').evaluate((f) => f.classList.contains('field-invalid')));
    assert.strictEqual(await field('eta').locator('input[name=value]').inputValue(), 'tanti');
    assert.ok((await page.textContent('#details')).includes('Altri campi'));
    assert.strictEqual(await page.locator('#details form.field-free[data-field="umore"]').count(), 1);
    assert.strictEqual(await field('ruolo').locator('select').count(), 1);
    assert.strictEqual(await field('vivo').locator('input[type=checkbox]').count(), 1);
    assert.strictEqual(await field('descrizione').locator('textarea').count(), 1);

    // Numero con correzione del valore non valido.
    await field('eta').locator('input[name=value]').fill('34');
    await field('eta').locator('input[name=value]').press('Enter');
    await waitField('eta', (v) => v === 34, 'età');
    await page.waitForFunction(() => !document.querySelector('#details form[data-field="eta"]').classList.contains('field-invalid'));
    // Valore sbagliato: messaggio, il file non cambia.
    await field('eta').locator('input[name=value]').fill('-3');
    await field('eta').locator('input[name=value]').press('Enter');
    await page.waitForSelector('.toast:has-text("Età")');
    assert.strictEqual(anna().fields.eta, 34);
    // Il pannello torna a mostrare il valore salvato, e Invio non ha ricaricato la pagina.
    await page.waitForFunction(() => document.querySelector('#details form[data-field="eta"] input[name=value]').value === '34');
    assert.ok(!page.url().includes('field='));

    // Data all'italiana, mostrata all'italiana.
    await page.waitForSelector('#details form[data-field="nascita"] input[name=value]');
    await field('nascita').locator('input[name=value]').fill('3/3/1952');
    await field('nascita').locator('input[name=value]').press('Enter');
    await waitField('nascita', (v) => v === '1952-03-03', 'data');
    await page.waitForFunction(() => document.querySelector('#details form[data-field="nascita"] input[name=value]').value === '3 marzo 1952');

    // Scelta, scelte multiple, sì/no.
    await field('ruolo').locator('select').selectOption('protagonista');
    await waitField('ruolo', (v) => v === 'protagonista', 'ruolo');
    await field('generi').locator('input[value="storico"]').check();
    await waitField('generi', (v) => JSON.stringify(v) === '["storico"]', 'generi 1');
    await field('generi').locator('input[value="giallo"]').check();
    await waitField('generi', (v) => JSON.stringify(v) === '["giallo","storico"]', 'generi 2');
    await field('vivo').locator('input[type=checkbox]').check();
    await waitField('vivo', (v) => v === true, 'vivo');
    await field('vivo').locator('input[type=checkbox]').uncheck();
    await waitField('vivo', (v) => v === undefined, 'vivo tolto');

    // Etichette, indirizzo (senza schema prende https://), testo lungo.
    await field('temi').locator('input[name=value]').fill('perdono, montagna, Perdono');
    await field('temi').locator('input[name=value]').press('Enter');
    await waitField('temi', (v) => JSON.stringify(v) === '["perdono","montagna"]', 'temi');
    await field('sito').locator('input[name=value]').fill('example.org/anna');
    await field('sito').locator('input[name=value]').press('Enter');
    await waitField('sito', (v) => v === 'https://example.org/anna', 'sito');
    await page.waitForSelector('#details form[data-field="sito"] a.field-open');
    await field('descrizione').locator('textarea').fill('Alta.\nParla poco.');
    await field('descrizione').locator('textarea').blur();
    await waitField('descrizione', (v) => v === 'Alta.\nParla poco.', 'descrizione');

    // Immagine: scelta del file per il ritratto.
    const png = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==', 'base64');
    const file = path.join(SP, 'ritratto.png'); fs.writeFileSync(file, png);
    const [chooser] = await Promise.all([page.waitForEvent('filechooser'), field('ritratto').locator('[data-field-image]').click()]);
    await chooser.setFiles(file);
    const src = await waitField('ritratto', (v) => /^media\/[0-9a-f]{32}\.png$/.test(v || ''), 'ritratto');
    await page.waitForSelector('#details form[data-field="ritratto"] img');
    await field('ritratto').locator('[data-field-clear]').click();
    await waitField('ritratto', (v) => v === undefined, 'ritratto tolto');
    log('ritratto:', src);

    // Parola "elemento" nell'interfaccia.
    assert.ok((await page.textContent('header')).includes('Nuovo elemento'));
    await page.screenshot({ path: path.join(SP, 'campi.png') });
    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error('ERRORE', e.message, errs); process.exitCode = 1;
    await page.screenshot({ path: path.join(SP, 'campi.png') });
  } finally { await browser.close(); srv.kill(); }
})();
