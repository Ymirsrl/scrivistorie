// Prova nel browser dell'importazione di una cartella Markdown: scelta della cartella,
// anteprima, esclusione di alcuni file, tipi, spazio nuovo; poi controllo dell'albero e di un
// testo. Uso: node web/e2e/importa.cjs <cartella-temporanea> target/debug/scrivistorie [cartella-da-importare]
// Senza cartella da importare ne crea una piccola di prova.
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN, SRC] = process.argv.slice(2);
const DATA = path.join(SP, 'importa-data'); const PORT = 47998;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

function sampleFolder() {
  const root = path.join(SP, 'importa-src', 'Racconti');
  fs.rmSync(path.dirname(root), { recursive: true, force: true });
  const w = (p, t) => { fs.mkdirSync(path.dirname(path.join(root, p)), { recursive: true }); fs.writeFileSync(path.join(root, p), t); };
  w('Best of.md', '---\ntitle: Best of\n---\n\n# Best of\n\n‍\n');
  w('Best of/Clima.md', '---\ntitle: Clima\nstato: bozza\nscritto: 2024-05-01\nanno: 2001\ndate: 2024-01-01\nparole_chiave: [neve, erba]\n---\n\n# Clima\n\nSi chinò per strappare **qualche** filo\nd\'erba secca.\n\n***\n\nPoi [[Inverno]].\n\n![Neve sul tetto](../Pictures/neve%20alta.png)\n\n![Foto perduta](../Pictures/perduta.jpg)\n');
  w('Best of/Inverno.md', '---\nstato: bozza\nscritto: 3 marzo 2023\n---\n\n# Inverno\n\nNeve.\n');
  w('Best of/Primavera.md', '---\ntitle: Primavera\nstato: finale\nscritto: 2022\nanno: duemila\n---\n\nFiori.\n');
  w('AGENTS.md', 'istruzioni');
  w('Pictures/a.png', 'x');
  // Un PNG vero 1×1, citato da Clima.
  fs.writeFileSync(path.join(root, 'Pictures/neve alta.png'), Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==', 'base64'));
  return root;
}

(async () => {
  const src = SRC || sampleFolder();
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1300, height: 850 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'Esistente'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    // Un campo che il tipo dei file ha già: «anno» dell'intestazione ci va da solo.
    if (!SRC) {
      const r = await page.evaluate(() => fetch('/api/schema/types/capitolo/fields', { method: 'POST', headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ label: 'Anno', kind: 'number', decimals: 0 }) }).then((r) => r.status));
      assert.strictEqual(r, 200);
    }
    await page.click('.menu-button:text("File")'); await page.click('.menu-items [data-action="import"]');
    const started = Date.now();
    await page.setInputFiles('#import-dialog input[name=folder]', src);
    await page.waitForSelector('#import-dialog .import-plan:not([hidden])', { timeout: 120000 });
    log('analisi in', Date.now() - started, 'ms —', await page.textContent('#import-dialog .import-summary'));
    const name = path.basename(src);
    assert.strictEqual(await page.inputValue('#import-dialog input[name=space_name]'), name);
    const report = await page.$$eval('#import-dialog .import-report li', (l) => l.map((x) => x.textContent));
    log('resoconto:', report.join(' · '));
    // Fuori i file di istruzioni per gli assistenti, se ci sono.
    for (const k of ['AGENTS.md', 'CLAUDE.md', 'GEMINI.md']) {
      const box = page.locator(`#import-dialog .import-tree input[data-key="${k}"]`);
      if (await box.count()) await box.uncheck();
    }
    await page.screenshot({ path: path.join(SP, 'importa-anteprima.png') });
    await page.selectOption('#import-dialog select[name=file_type]', SRC ? 'racconto' : 'capitolo');
    if (!SRC) {
      // Dividere ogni file: l'albero mostra i pezzi, senza casella, e tiene le spunte tolte.
      await page.selectOption('#import-dialog select[name=dividi]', 'scena');
      await page.waitForSelector('#import-dialog .import-tree .import-piece:has-text("Scena 1")', { state: 'attached' });
      assert.strictEqual(await page.locator('#import-dialog .import-tree .import-piece input').count(), 0, 'i pezzi non hanno casella');
      assert.ok(!(await page.locator('#import-dialog .import-tree input[data-key="AGENTS.md"]').isChecked()), 'AGENTS resta fuori');
      await page.selectOption('#import-dialog select[name=dividi]', '');
      await page.waitForFunction(() => !document.querySelector('#import-dialog .import-tree .import-piece'));
      log('anteprima dei pezzi: ok');
    }
    if (!SRC) {
      // Campi delle intestazioni: proposte e scelte.
      const field = (k) => page.locator(`#import-dialog select[data-field="${k}"]`);
      await page.waitForFunction(() => document.querySelector('#import-dialog select[data-field="anno"] option[value="anno"]'));
      const chosen = {};
      for (const k of ['anno', 'date', 'stato', 'scritto', 'parole_chiave']) chosen[k] = await field(k).inputValue();
      log('proposte:', JSON.stringify(chosen));
      assert.deepStrictEqual(chosen, { anno: 'anno', date: '-', stato: '', scritto: '', parole_chiave: '' });
      const optionText = (k) => field(k).locator('option[value="+"]').textContent();
      assert.strictEqual(await optionText('stato'), '→ campo nuovo «stato» (scelta)');
      assert.strictEqual(await optionText('scritto'), '→ campo nuovo «scritto» (data)');
      assert.match(await page.textContent('#import-dialog .import-field:has(select[data-field="stato"]) .import-field-samples'), /bozza · finale/);
      await field('stato').selectOption('+'); await field('scritto').selectOption('+');
      await page.screenshot({ path: path.join(SP, 'importa-campi.png') });
    }
    const t0 = Date.now();
    await page.click('#import-dialog button[type=submit]');
    await page.waitForSelector('#import-dialog', { state: 'hidden', timeout: 300000 });
    const doneToast = await page.textContent('.toast:last-child');
    log('importazione in', Date.now() - t0, 'ms —', doneToast);
    if (!SRC) assert.ok(doneToast.includes('2 campi nuovi nello schema') && doneToast.includes('1 valore non convertito resta come testo'), doneToast);
    const space = page.locator('li.space', { has: page.locator(`.space-name:text-is("${name}")`) });
    await space.waitFor();
    await space.locator('.tree-root > .tree > .node .title').first().waitFor({ timeout: 60000 });
    const roots = await space.locator('.tree-root > .tree > .node > .row .title').allTextContents();
    log('primo livello:', roots.length, roots.slice(0, 8).join(', '), '…');
    assert.ok(!roots.includes('AGENTS'), 'AGENTS escluso');
    // Un testo: nella prova, Clima dentro Best of; con una cartella vera, il primo file.
    const [folder, note] = SRC ? [null, roots.find((r) => r) ] : ['Best of', 'Clima'];
    if (folder) await space.locator('.tree .row', { has: page.locator(`.title:text-is("${folder}")`) }).locator('.twisty').first().click();
    const leaf = SRC ? space.locator('.tree .row', { hasNot: page.locator('button.twisty') }).first() : space.locator(`.tree .row:has(.title:text-is("${note}"))`);
    const leafTitle = (await leaf.locator('.title').textContent()).trim();
    await leaf.click();
    await page.waitForSelector('.pane.active .cs-editor');
    await sleep(800);
    const text = await page.textContent('.pane.active .cs-editor');
    log(`${leafTitle}:`, text.slice(0, 160), '…');
    if (!SRC) assert.ok(text.includes('Si chinò per strappare'));
    if (!SRC) {
      // I valori convertiti nei file; quello che non si converte resta testo.
      const toast = await page.textContent('.toast:last-child').catch(() => '');
      const objs = (() => {
        const sp = fs.readdirSync(path.join(DATA, 'spaces')).map((d) => path.join(DATA, 'spaces', d, 'objects')).filter((d) => fs.existsSync(d));
        return sp.flatMap((d) => fs.readdirSync(d).filter((f) => f.endsWith('.json')).map((f) => JSON.parse(fs.readFileSync(path.join(d, f)))));
      })();
      const by = (t) => objs.find((o) => o.fields.titolo === t);
      log('Clima:', JSON.stringify(by('Clima').fields), '· Primavera:', JSON.stringify(by('Primavera').fields));
      assert.deepStrictEqual(
        { stato: by('Clima').fields.stato, scritto: by('Clima').fields.scritto, anno: by('Clima').fields.anno, date: by('Clima').fields.date, parole: by('Clima').fields.parole_chiave },
        { stato: 'bozza', scritto: '2024-05-01', anno: 2001, date: undefined, parole: ['neve', 'erba'] },
      );
      assert.strictEqual(by('Inverno').fields.scritto, '2023-03-03', 'data all\'italiana convertita');
      assert.deepStrictEqual([by('Primavera').fields.stato, by('Primavera').fields.scritto, by('Primavera').fields.anno], ['finale', '2022', 'duemila']);
      const schema = await page.evaluate(() => fetch('/api/schema').then((r) => r.json()));
      const cap = schema.types.find((t) => t.key === 'capitolo');
      const stato = cap.fields.find((f) => f.key === 'stato');
      assert.deepStrictEqual([stato.kind, stato.options.map((o) => o.key)], ['select', ['bozza', 'finale']]);
      assert.strictEqual(cap.fields.find((f) => f.key === 'scritto').kind, 'date');
      log('avviso:', toast);
    }
    assert.ok(!text.startsWith(leafTitle), 'il titolo non si ripete nel testo');
    if (!SRC) {
      assert.strictEqual(await page.locator('.pane.active .cs-editor strong').first().textContent(), 'qualche');
      assert.ok(await page.locator('.pane.active .cs-editor hr').count() === 1);
      assert.strictEqual(await page.locator('.pane.active .cs-ref').textContent(), 'Inverno');
      assert.strictEqual(await page.textContent('#details .type-badge'), 'Capitolo');
      // Immagini: quella trovata è nello spazio, quella senza file è un segnaposto.
      assert.ok(report.some((l) => l.includes('2 immagini: 1 trovata') && l.includes('1 file mancante')), report.join(' · '));
      await page.waitForFunction(() => [...document.querySelectorAll('.pane.active .cs-figure:not(.is-missing) .cs-figure-img')].some((i) => i.complete && i.naturalWidth === 1));
      assert.strictEqual(await page.locator('.pane.active .cs-figure.is-missing').count(), 1);
      assert.ok((await page.textContent('.pane.active .cs-figure.is-missing')).includes('Racconti/Pictures/perduta.jpg'));
    }
    await page.screenshot({ path: path.join(SP, 'importa.png') });
    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error('ERRORE', e.message, errs); process.exitCode = 1;
    await page.screenshot({ path: path.join(SP, 'importa.png') });
  } finally { await browser.close(); srv.kill(); }
})();
