// Prova nel browser dell'esportazione: dal pulsante del pannello dettagli (progetto intero,
// con le scene separate) e dal menu File (solo il documento attivo), con il file scaricato
// controllato riga per riga. Uso: node web/e2e/esporta.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'esporta-data'); const PORT = 47994;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1300, height: 800 }, acceptDownloads: true });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const row = (t) => page.locator('.tree .row', { has: page.locator(`.title:text-is("${t}")`) });
  const create = async (type, title, parent, text) => {
    const r = parent ? row(parent) : page.locator('.space-row').first(); await r.hover(); await r.locator('.add-child').click();
    await page.selectOption('#new-object-dialog select[name=type]', type);
    await page.fill('#new-object-dialog input[name=title]', title); await page.click('#new-object-dialog button[type=submit]');
    await page.waitForSelector(`.tab.active .tab-title:text("${title}")`);
    await page.locator('.pane.active .cs-editor').click();
    for (const part of text) {
      if (typeof part === 'object') { await page.keyboard.press('Control+b'); await page.keyboard.type(part.bold); await page.keyboard.press('Control+b'); }
      else await page.keyboard.type(part);
    }
    await sleep(900);
  };
  const exportNow = async () => {
    const [dl] = await Promise.all([page.waitForEvent('download'), page.click('#export-dialog button[type=submit]')]);
    const file = path.join(SP, `esporta-${Date.now()}.txt`); await dl.saveAs(file);
    return { name: dl.suggestedFilename(), text: fs.readFileSync(file, 'utf8') };
  };
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'Romanzi'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    await create('libro', 'Neve', null, ['Per chi aspetta.']);
    await create('capitolo', 'Il ritorno', 'Neve', ['Era ', { bold: 'tardi' }, '.']);
    await create('scena', 'Stazione', 'Il ritorno', ['Il treno arrivò.']);
    await create('scena', 'Casa', 'Il ritorno', ['La porta era aperta.']);

    // Dal pannello dettagli del libro: progetto intero.
    await row('Neve').click(); await page.waitForSelector('#details .details-actions [data-action="export"]');
    await page.click('#details [data-action="export"]');
    assert.strictEqual(await page.textContent('#export-dialog .dialog-parent strong'), 'Neve');
    await page.selectOption('#export-dialog select[name=format]', 'md');
    assert.ok(await page.isHidden('#export-dialog .export-template'), 'il Markdown non usa modelli');
    await page.waitForSelector('#export-dialog input[name=title_type][value=capitolo]');
    assert.deepStrictEqual(
      await page.$$eval('#export-dialog input[name=title_type]', (l) => l.map((i) => [i.value, i.checked])),
      [['capitolo', true], ['scena', false]],
    );
    await page.screenshot({ path: path.join(SP, 'esporta-titoli.png') });
    let f = await exportNow();
    log('file:', f.name); console.log(f.text);
    assert.strictEqual(f.name, 'Neve.md');
    assert.strictEqual(f.text, '# Neve\n\nPer chi aspetta.\n\n## Il ritorno\n\nEra **tardi**.\n\nIl treno arrivò.\n\n* * *\n\nLa porta era aperta.\n');

    // Dal menu File, solo il documento attivo, con i titoli delle scene: le scelte si ricordano.
    await row('Il ritorno').click(); await sleep(400);
    await page.click('.menu-button:text("File")'); await page.click('[data-action="export"]');
    assert.strictEqual(await page.textContent('#export-dialog .dialog-parent strong'), 'Il ritorno');
    await page.check('#export-dialog input[name=scope][value=single]');
    assert.ok(await page.isHidden('#export-dialog .export-titles-print'), 'senza figli niente caselle');
    assert.ok(await page.isHidden('#export-dialog .export-contents'));
    f = await exportNow();
    assert.strictEqual(f.text, '# Il ritorno\n\nEra **tardi**.\n');
    await page.click('#details [data-action="export"]');
    assert.ok(await page.isChecked('#export-dialog input[name=scope][value=single]'), 'la scelta resta');
    await page.check('#export-dialog input[name=scope][value=tree]');
    // Caselle dei titoli: un tipo per riga con il numero di oggetti; la scena parte senza spunta.
    await page.waitForSelector('#export-dialog input[name=title_type][value=scena]');
    const boxes = await page.$$eval('#export-dialog .export-title-list label', (l) => l.map((x) => x.textContent.trim().replace(/\s+/g, ' ')));
    log('titoli da stampare:', boxes.join(' | '));
    assert.deepStrictEqual(boxes, ['Scena (2)']);
    assert.ok(!(await page.isChecked('#export-dialog input[name=title_type][value=scena]')));
    await page.check('#export-dialog input[name=title_type][value=scena]');
    f = await exportNow();
    assert.ok(f.text.includes('## Stazione\n\nIl treno arrivò.\n\n## Casa'), f.text);

    // PDF con un modello di pagina scelto dall'elenco del server.
    await page.click('#details [data-action="export"]');
    await page.selectOption('#export-dialog select[name=format]', 'pdf');
    await page.waitForSelector('#export-dialog select[name=template] option[value="manoscritto-a4"]', { state: 'attached' });
    const templates = await page.$$eval('#export-dialog select[name=template] option', (o) => o.map((x) => x.textContent));
    log('modelli:', templates.join(', '));
    assert.ok(await page.isHidden('#export-dialog .export-md-only'));
    await page.selectOption('#export-dialog select[name=template]', 'manoscritto-a4');
    assert.ok((await page.textContent('#export-dialog .template-description')).includes('cartella editoriale'));
    await page.screenshot({ path: path.join(SP, 'esporta-pdf.png') });
    const [dl] = await Promise.all([page.waitForEvent('download', { timeout: 30000 }), page.click('#export-dialog button[type=submit]')]);
    const pdfFile = path.join(SP, 'esporta-ritorno.pdf'); await dl.saveAs(pdfFile);
    const pdf = fs.readFileSync(pdfFile);
    log('PDF:', dl.suggestedFilename(), pdf.length, 'byte');
    assert.strictEqual(dl.suggestedFilename(), 'Il ritorno.pdf');
    assert.strictEqual(pdf.subarray(0, 4).toString(), '%PDF');
    // Typst con lo stesso modello: il sorgente si può scaricare e ricompilare altrove.
    await page.click('#details [data-action="export"]');
    await page.selectOption('#export-dialog select[name=format]', 'typ');
    await page.waitForSelector('#export-dialog select[name=template] option[value="manoscritto-a4"]', { state: 'attached' });
    assert.strictEqual(await page.inputValue('#export-dialog select[name=template]'), 'manoscritto-a4', 'il modello scelto si ricorda');
    f = await exportNow();
    assert.strictEqual(f.name, 'Il ritorno.typ');
    assert.ok(f.text.startsWith('// nome: Manoscritto A4') && f.text.includes('#strong[tardi]'), f.text.slice(0, 200));
    await page.screenshot({ path: path.join(SP, 'esporta.png') });

    // Word, per InDesign: niente modello di pagina; si leggono stili e testo dei paragrafi.
    await page.click('#details [data-action="export"]');
    await page.selectOption('#export-dialog select[name=format]', 'docx');
    assert.ok(await page.isHidden('#export-dialog .export-template'), 'il DOCX non usa modelli di pagina');
    const [dx] = await Promise.all([page.waitForEvent('download'), page.click('#export-dialog button[type=submit]')]);
    assert.strictEqual(dx.suggestedFilename(), 'Il ritorno.docx');
    const docxFile = path.join(SP, 'esporta-ritorno.docx'); await dx.saveAs(docxFile);
    const py = require('child_process').spawnSync('python3', ['-I', '-c',
      `import sys, zipfile
import xml.etree.ElementTree as ET
W = '{http://schemas.openxmlformats.org/wordprocessingml/2006/main}'
z = zipfile.ZipFile(sys.argv[1])
nomi = {s.get(W + 'styleId'): s.find(W + 'name').get(W + 'val') for s in ET.fromstring(z.read('word/styles.xml')).iter(W + 'style')}
def riga(p):
    stile = p.find(W + 'pPr/' + W + 'pStyle')
    nome = nomi[stile.get(W + 'val')] if stile is not None else 'Normal'
    return nome + ':' + ''.join(t.text or '' for t in p.iter(W + 't'))
print('|'.join(riga(p) for p in ET.fromstring(z.read('word/document.xml')).iter(W + 'p')))`, docxFile], { encoding: 'utf8' });
    log('docx:', py.stdout.trim(), py.stderr.trim());
    assert.ok(py.stdout.startsWith('heading 1:Il ritorno|Normal:Era tardi.'), py.stdout + py.stderr);

    // OpenDocument: stesso dialogo, niente modello di pagina; zip con `mimetype` per primo, non compresso.
    await page.click('#details [data-action="export"]');
    await page.selectOption('#export-dialog select[name=format]', 'odt');
    assert.ok(await page.isHidden('#export-dialog .export-template'), "l'ODT non usa modelli di pagina");
    const [od] = await Promise.all([page.waitForEvent('download'), page.click('#export-dialog button[type=submit]')]);
    assert.strictEqual(od.suggestedFilename(), 'Il ritorno.odt');
    const odtFile = path.join(SP, 'esporta-ritorno.odt'); await od.saveAs(odtFile);
    const odtHead = fs.readFileSync(odtFile).subarray(0, 120).toString('latin1');
    log('odt:', JSON.stringify(odtHead.slice(26, 80)));
    assert.ok(odtHead.startsWith('PK\x03\x04') && odtHead.includes('mimetype' + 'application/vnd.oasis.opendocument.text'), odtHead);

    // Contenuti per tipo: un appunto nel libro, escluso dall'esportazione.
    await create('appunto', 'Da rivedere', 'Neve', ['Nota da non esportare.']);
    await row('Neve').click(); await page.waitForSelector('#details .details-actions [data-action="export"]');
    await page.click('#details [data-action="export"]');
    await page.waitForSelector('#export-dialog input[name=content_type][value=appunto]');
    assert.ok(await page.isChecked('#export-dialog input[name=content_type][value=appunto]'), 'di default si esporta tutto');
    await page.selectOption('#export-dialog select[name=format]', 'md');
    await page.uncheck('#export-dialog input[name=content_type][value=appunto]');
    assert.ok(await page.isDisabled('#export-dialog input[name=title_type][value=appunto]'), 'il titolo di un tipo escluso non conta');
    f = await exportNow();
    assert.ok(!f.text.includes('Nota da non esportare') && !f.text.includes('Da rivedere') && f.text.includes('Il treno arrivò.'), f.text);
    // La scelta si ricorda.
    await page.click('#details [data-action="export"]');
    await page.waitForSelector('#export-dialog input[name=content_type][value=appunto]');
    assert.ok(!(await page.isChecked('#export-dialog input[name=content_type][value=appunto]')));
    await page.click('#export-dialog button:text-is("Annulla")');

    // Il libro intero con i titoli delle scene: PDF con l'indice (modelli veri, numeri di pagina).
    await row('Neve').click(); await page.waitForSelector('#details .details-actions [data-action="export"]');
    await page.click('#details [data-action="export"]');
    await page.waitForSelector('#export-dialog input[name=title_type][value=scena]');
    await page.check('#export-dialog input[name=title_type][value=scena]');
    await page.check('#export-dialog input[name=scope][value=tree]');
    assert.ok(await page.isVisible('#export-dialog .export-tree-only'), 'indice e file separati, con i figli');
    assert.ok(await page.isChecked('#export-dialog input[name=toc]'), 'indice di default');
    await page.selectOption('#export-dialog select[name=format]', 'pdf');
    await page.selectOption('#export-dialog select[name=template]', 'romanzo-a5');
    const [pi] = await Promise.all([page.waitForEvent('download', { timeout: 60000 }), page.click('#export-dialog button[type=submit]')]);
    const neveFile = path.join(SP, 'esporta-neve.pdf'); await pi.saveAs(neveFile);
    const txt = require('child_process').spawnSync('pdftotext', ['-layout', neveFile, '-'], { encoding: 'utf8' }).stdout;
    log('indice nel PDF:', txt.split('\n').filter((l) => /Indice|Stazione|Casa|ritorno/.test(l)).slice(0, 5).map((l) => l.trim()).join(' / '));
    assert.ok(/Indice/.test(txt) && /Stazione[\s.\u2060]*\d+/.test(txt), 'indice con i numeri di pagina');

    // Un file per figlio: zip di DOCX (la dedica del libro ha un file suo).
    await page.click('#details [data-action="export"]');
    await page.selectOption('#export-dialog select[name=format]', 'docx');
    await page.check('#export-dialog input[name=split][value="1"]');
    const [zd] = await Promise.all([page.waitForEvent('download'), page.click('#export-dialog button[type=submit]')]);
    assert.strictEqual(zd.suggestedFilename(), 'Neve.zip');
    const zipFile = path.join(SP, 'esporta-neve.zip'); await zd.saveAs(zipFile);
    const names = require('child_process').spawnSync('python3', ['-I', '-c',
      'import zipfile,sys; print("|".join(zipfile.ZipFile(sys.argv[1]).namelist()))', zipFile], { encoding: 'utf8' }).stdout.trim();
    log('zip:', names);
    assert.strictEqual(names, '0 - Indice.docx|1 - Neve.docx|2 - Il ritorno.docx');
    // Le scelte si ricordano, anche "un file per figlio".
    await page.click('#details [data-action="export"]');
    assert.ok(await page.isChecked('#export-dialog input[name=split][value="1"]'));
    await page.check('#export-dialog input[name=split][value="0"]');
    await page.click('#export-dialog button:text-is("Annulla")');

    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error('ERRORE', e.message, errs); process.exitCode = 1;
    await page.screenshot({ path: path.join(SP, 'esporta.png') });
  } finally { await browser.close(); srv.kill(); }
})();
