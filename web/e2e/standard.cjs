// Prova nel browser del pacchetto standard (fase 6.5) e dei collegamenti con il resto (6.6):
// caricamento dal dialogo "Tipi e campi" con i controlli (versione che cresce, motivi del
// rifiuto), il tipo nuovo subito tra quelli proposti, conteggi d'uso nel dialogo, vista Tipi
// con i plurali, frontespizio dell'esportazione con le etichette.
// Uso: node web/e2e/standard.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'standard-data'); const PORT = 47992;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);
const id = (n) => `01a1b7c0-0000-7000-8000-0000000d${String(n).padStart(4, '0')}`;
const pkg = (version, extra = []) => JSON.stringify({
  format: 1, version,
  types: [
    { format: 1, id: id(1), key: 'episodio', label: 'Episodio', plural: 'Episodi', fields: [
      { id: id(2), key: 'titolo', label: 'Titolo', kind: 'text' },
      { id: id(3), key: 'stagione', label: 'Stagione', kind: 'select', options: [{ id: id(4), key: 'prima', label: 'Prima stagione' }] },
      ...extra,
    ] },
  ],
});

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1300, height: 900 }, acceptDownloads: true });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const ed = '#schema-editor';
  const openSchema = async () => {
    await page.click('.menu-brand .menu-button'); await page.click('.menu-brand [data-action="schema"]');
    await page.waitForSelector(`${ed} .schema-rel-list`);
  };
  const upload = (text) => page.setInputFiles(`${ed} .schema-standard-upload input[type=file]`, { name: 'pacchetto.json', mimeType: 'application/json', buffer: Buffer.from(text) });
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'Serie'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const space = page.url().match(/\/s\/([0-9a-f-]+)/)[1];

    // Nessun pacchetto; poi la versione 1.
    await openSchema();
    await page.click(`${ed} .schema-standard-link`);
    await page.waitForSelector(`${ed} .schema-head h3:text("Pacchetto standard")`);
    assert.strictEqual((await page.textContent(`${ed} .schema-level`)).trim(), 'nessuno');
    await upload(pkg(1));
    await page.waitForFunction(() => /versione 1/.test(document.querySelector('#schema-editor .schema-level')?.textContent || ''));
    assert.match(await page.textContent(`${ed} .schema-rel-summary`), /Tipi\s*1/);
    assert.strictEqual(await page.locator(`${ed} a[href="/api/schema/standard/file"]`).count(), 1);
    // Il tipo del pacchetto è nell'elenco, con il lucchetto dello standard.
    assert.ok(await page.locator(`${ed} .schema-type-link[data-type="episodio"] .schema-lock`).count());
    // La stessa versione: rifiutata, con il motivo; niente cambia.
    await upload(pkg(1));
    await page.waitForSelector(`${ed} .schema-standard-errors:not([hidden])`);
    const why = await page.textContent(`${ed} .schema-standard-errors`);
    log('rifiuto:', why.replace(/\s+/g, ' ').trim());
    assert.match(why, /la versione deve crescere/);
    // Una versione che toglie un'opzione: rifiutata.
    const noOption = JSON.parse(pkg(2)); noOption.types[0].fields[1].options = [];
    await upload(JSON.stringify(noOption));
    await page.waitForFunction(() => /perde l'opzione «Prima stagione»/.test(document.querySelector('#schema-editor .schema-standard-errors').textContent));
    // La versione 2 che aggiunge un campo: accettata.
    await upload(pkg(2, [{ id: id(5), key: 'durata', label: 'Durata', kind: 'number', decimals: 0, unit: 'minuti' }]));
    await page.waitForFunction(() => /versione 2/.test(document.querySelector('#schema-editor .schema-level')?.textContent || ''));
    await page.screenshot({ path: path.join(SP, 'standard.png') });
    await page.click('#schema-dialog .dialog-title-row button');

    // Il tipo nuovo si propone subito; elementi di prova (anche via API).
    await page.waitForFunction(() => [...document.querySelectorAll('#new-object-dialog select[name=type] option')].some((o) => o.value === 'episodio'));
    await page.evaluate(async (space) => {
      const post = (body) => fetch(`/api/spaces/${space}/objects`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) });
      await post({ type: 'episodio', fields: { titolo: 'Pilota', stagione: 'prima', durata: 52 } });
      await post({ type: 'episodio', fields: { titolo: 'Il ritorno' } });
      await post({ type: 'personaggio', fields: { nome: 'Anna' } });
    }, space);

    // Conteggi nel dialogo.
    await openSchema();
    assert.strictEqual(await page.textContent(`${ed} .schema-type-link[data-type="episodio"] .schema-uses`), '2');
    await page.click(`${ed} .schema-type-link[data-type="episodio"]`);
    await page.waitForSelector(`${ed} .schema-head h3:text("Episodio")`);
    assert.strictEqual(await page.textContent(`${ed} .schema-field[data-field="stagione"] .schema-uses`), '1 elemento');
    assert.strictEqual(await page.textContent(`${ed} .schema-field[data-field="titolo"] .schema-uses`), '2 elementi');
    await page.click('#schema-dialog .dialog-title-row button');

    // Vista Tipi: i plurali dello schema.
    await page.click('#left button[data-view="types"]');
    await page.waitForSelector('.type-group');
    // Il nome e il numero, senza gli strumenti del gruppo (raggruppa…, ▦).
    const heads = await page.$$eval('.type-group h3, .type-group h4', (l) => l.map((h) => [...h.childNodes].filter((n) => !(n.classList && n.classList.contains('type-group-tools'))).map((n) => n.textContent).join('').replace(/\s+/g, ' ').trim()));
    log('vista Tipi:', heads.join(' | '));
    assert.ok(heads.includes('Personaggi 1') && heads.includes('Episodi 2'), heads.join(' | '));

    // Esportazione HTML di «Pilota»: le etichette e l'opzione per nome.
    const html = await page.evaluate(async (space) => {
      const list = await (await fetch(`/api/spaces/${space}/search?q=Pilota`)).json();
      const r = await fetch(`/api/spaces/${space}/objects/${list[0].object}/export?format=html&metadata=1`);
      return r.text();
    }, space);
    assert.ok(html.includes('<dt>Stagione</dt><dd>Prima stagione</dd>') && html.includes('<dt>Durata</dt><dd>52 minuti</dd>'), html.slice(0, 1500));

    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error('ERRORE', e.message, errs); process.exitCode = 1;
    await page.screenshot({ path: path.join(SP, 'standard.png') });
  } finally { await browser.close(); srv.kill(); }
})();
