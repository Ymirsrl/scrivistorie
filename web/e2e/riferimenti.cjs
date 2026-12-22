// Prova nel browser dei riferimenti con un testo diverso dal titolo:
// alias nel menu `[[`, collegamento del testo selezionato (con `[` e con il pulsante della
// barra), modifica di un riferimento con il doppio clic (testo, "segui il titolo", togli il
// collegamento), con i file e l'esportazione controllati.
// Uso: node web/e2e/riferimenti.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'riferimenti-data'); const PORT = 47997;
// La cartella dello spazio creato dalla prova (non quella del cestino).
const userSpace = (data) => require('fs').readdirSync(require('path').join(data, 'spaces'))
  .find((d) => !/"kind": "trash"/.test(require('fs').readFileSync(require('path').join(data, 'spaces', d, 'space.json'), 'utf8')));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1300, height: 800 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const objects = () => {
    const dir = path.join(DATA, 'spaces', userSpace(DATA), 'objects');
    return fs.readdirSync(dir).map((f) => JSON.parse(fs.readFileSync(path.join(dir, f))));
  };
  const byTitle = (t) => objects().find((o) => (o.fields.nome || o.fields.titolo) === t);
  const segments = () => byTitle('Porto').body[0].content;
  const create = async (type, title) => {
    const r = page.locator('.space-row').first(); await r.hover(); await r.locator('.add-child').click();
    await page.selectOption('#new-object-dialog select[name=type]', type);
    await page.fill('#new-object-dialog input[name=title]', title); await page.click('#new-object-dialog button[type=submit]');
    await page.waitForSelector(`.tab.active .tab-title:text("${title}")`);
  };
  const editor = () => page.locator('.pane.active .cs-editor');
  // Seleziona nel paragrafo la parola `word` (l'ultima occorrenza).
  const selectWord = (word) => page.evaluate((w) => {
    const ed = document.querySelector('.pane.active .cs-editor');
    const walker = document.createTreeWalker(ed, NodeFilter.SHOW_TEXT);
    let node = null; let at = -1;
    while (walker.nextNode()) { const i = walker.currentNode.textContent.lastIndexOf(w); if (i >= 0) { node = walker.currentNode; at = i; } }
    const r = document.createRange(); r.setStart(node, at); r.setEnd(node, at + w.length);
    ed.focus(); getSelection().removeAllRanges(); getSelection().addRange(r);
  }, word).then(() => sleep(200)); // ProseMirror legge la selezione del DOM con un evento successivo
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'Romanzi'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    await create('personaggio', 'John Smith');
    await page.fill('#details #f-alias', 'John, Smith, il signor Smith'); await page.press('#details #f-alias', 'Tab');
    await page.waitForSelector('#details input[value="John, Smith, il signor Smith"]');
    await create('scena', 'Porto');
    await editor().click();

    // 1. Alias nel menu `[[`.
    await page.keyboard.type('Arrivò [[Smi');
    await page.waitForSelector('.refmenu .refmenu-item:has-text("→ John Smith")');
    const menu = await page.$$eval('.refmenu .refmenu-item:not(.create)', (r) => r.map((x) => x.textContent));
    log('menu [[Smi:', menu.join(' | '));
    assert.deepStrictEqual(menu, ['John Smithpersonaggio', 'Smith→ John Smith', 'il signor Smith→ John Smith']);
    await page.keyboard.press('ArrowDown'); await page.keyboard.press('Enter');
    await page.waitForSelector('.pane.active .cs-ref:text-is("Smith")');

    // 2. Testo selezionato + `[`.
    await page.keyboard.type('e poi John salutò il porto.');
    await selectWord('John');
    await page.keyboard.type('[');
    await page.waitForSelector('.refmenu .refmenu-input:visible');
    assert.strictEqual(await page.inputValue('.refmenu .refmenu-input'), 'John');
    await page.waitForSelector('.refmenu .refmenu-item:has-text("John Smith")');
    await page.keyboard.press('Enter');
    await page.waitForSelector('.pane.active .cs-ref:text-is("John")');
    // 2b. Con il pulsante della barra, cercando un nome diverso dal testo selezionato.
    await selectWord('porto');
    await page.click('.pane.active .toolbar [data-cmd="ref"]');
    await page.waitForSelector('.refmenu .refmenu-input:visible');
    await page.fill('.refmenu .refmenu-input', 'signor');
    await page.waitForSelector('.refmenu .refmenu-item:has-text("il signor Smith")');
    await page.keyboard.press('Enter');
    await page.waitForSelector('.pane.active .cs-ref:text-is("porto")');
    await sleep(1200);
    const johnId = byTitle('John Smith').id;
    const refs = () => segments().filter((s) => s.ref).map((s) => [s.anchor, s.display || 'static', s.ref === johnId]);
    log('riferimenti:', JSON.stringify(refs()));
    assert.deepStrictEqual(refs(), [['Smith', 'static', true], ['John', 'static', true], ['porto', 'static', true]]);
    assert.strictEqual(await editor().textContent(), 'Arrivò Smith e poi John salutò il porto.');

    // 3. Doppio clic: cambia il testo.
    await page.dblclick('.pane.active .cs-ref:text-is("Smith")');
    await page.waitForSelector('.refedit .refedit-open:text("John Smith")');
    await page.fill('.refedit .refedit-anchor', 'Mr. Smith'); await page.keyboard.press('Enter');
    await page.waitForSelector('.pane.active .cs-ref:text-is("Mr. Smith")');
    assert.strictEqual(await page.locator('.tab').count(), 2, 'il doppio clic non apre il personaggio');
    // ... poi "segui il titolo", e il titolo cambia.
    await sleep(300); // due doppi clic di seguito, troppo vicini, il browser li conta come uno solo
    await page.dblclick('.pane.active .cs-ref:text-is("Mr. Smith")');
    await page.check('.refedit .refedit-dynamic'); await page.click('.refedit .refedit-apply');
    await page.waitForSelector('.pane.active .cs-ref[data-display="dynamic"]:text-is("John Smith")');
    await page.click('.tab:has-text("John Smith")');
    await page.waitForSelector('#details .details-head h2:text-is("John Smith")');
    await page.fill('#details input[value="John Smith"]', 'Jack Smith'); await page.press('#details input[value="John Smith"]', 'Tab');
    await page.waitForSelector('#details .details-head h2:text-is("Jack Smith")');
    await page.click('.tab:has-text("Porto")');
    await page.waitForSelector('.pane.active .cs-ref[data-display="dynamic"]:text-is("Jack Smith")');
    // ... e togli il collegamento: il testo resta.
    await page.dblclick('.pane.active .cs-ref:text-is("porto")');
    await page.click('.refedit .refedit-unlink');
    await page.waitForFunction(() => ![...document.querySelectorAll('.pane.active .cs-ref')].some((r) => r.textContent === 'porto'));
    await sleep(1200);
    log('riferimenti dopo le modifiche:', JSON.stringify(refs()));
    assert.deepStrictEqual(refs().map((r) => r.slice(0, 2)), [['John Smith', 'dynamic'], ['John', 'static']]);
    assert.ok(JSON.stringify(segments()).includes('salutò il porto.'));
    await page.screenshot({ path: path.join(SP, 'riferimenti.png') });

    // L'esportazione usa il titolo attuale per il riferimento dinamico.
    const space = userSpace(DATA);
    const exported = await page.evaluate(async (u) => (await fetch(u)).text(), `/api/spaces/${space}/objects/${byTitle('Porto').id}/export?format=md&scope=single`);
    log('esportato:', JSON.stringify(exported));
    assert.ok(exported.includes('Arrivò Jack Smith e poi John salutò il porto.'), exported);

    // Un clic singolo apre ancora il personaggio.
    await page.click('.pane.active .cs-ref:text-is("John")');
    await page.waitForSelector('.tab.active .tab-title:text("Jack Smith")');

    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error('ERRORE', e.message, errs); process.exitCode = 1;
    await page.screenshot({ path: path.join(SP, 'riferimenti.png') });
  } finally { await browser.close(); srv.kill(); }
})();
