// Prova nel browser del controllo ortografico (correttore.js, docs/ortografia.md).
// Senza dizionario: l'avviso, il dialogo dei dizionari, «Scarica» (da un piccolo server locale
// al posto di LibreOffice). Poi le parole sbagliate sottolineate, i suggerimenti con il tasto
// destro, «Aggiungi al dizionario», una parola scritta dopo, l'interruttore del menu Vista.
// Uso: node web/e2e/correttore.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const http = require('http'); const { spawn } = require('child_process');
const { randomUUID } = require('crypto');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'correttore-data'); const PORT = 48161; const DICT_PORT = 48162;
const SHOTS = path.join(SP, 'correttore-shots');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

// Il «catalogo»: it_IT/it_IT.aff e .dic, piccoli.
const AFF = 'SET UTF-8\nTRY aeioulnrstcdmpbgfvhzqà\nPFX L Y 1\nPFX L 0 l\' .\n';
const WORDS = ['il', 'ghiaione', 'si', 'mosse', 'di', 'notte', 'nel', 'rifugio', 'rifugi', 'poi', 'tutti', 'uscirono', 'albero/L'];
const DIC = `${WORDS.length}\n${WORDS.join('\n')}\n`;
const dictServer = http.createServer((req, res) => {
  if (req.url === '/it_IT/it_IT.aff') return res.end(AFF);
  if (req.url === '/it_IT/it_IT.dic') return res.end(DIC);
  res.statusCode = 404;
  res.end();
});

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  fs.mkdirSync(SHOTS, { recursive: true });
  await new Promise((r) => dictServer.listen(DICT_PORT, '127.0.0.1', r));
  const env = { ...process.env, SCRIVISTORIE_DIZIONARI_URL: `http://127.0.0.1:${DICT_PORT}/`, SCRIVISTORIE_SENZA_DIZIONARI_DI_SISTEMA: '1' };
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], { stdio: 'ignore', env }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'Ortografia'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const space = page.url().split('/s/')[1];
    const body = [{ id: randomUUID(), type: 'paragraph', content: [{ text: 'Il ghiaione si mose di notte nel rifuggio.' }] }];
    const id = await page.evaluate(async ([space, body]) => {
      const r = await fetch(`/api/spaces/${space}/objects`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'capitolo', fields: { titolo: 'La frana' }, body }) });
      return (await r.json()).object.id;
    }, [space, body]);
    const text = () => page.evaluate(async ([space, id]) => (await (await fetch(`/api/spaces/${space}/objects/${id}`)).json()).object.body.map((b) => b.content.map((s) => s.text).join('')).join('|'), [space, id]);
    await page.reload();
    await page.click(`.row[data-open="${id}"]`);
    const ed = '.pane.active .cs-editor';
    await page.waitForSelector(`${ed}:has-text("ghiaione")`);
    assert.strictEqual(await page.getAttribute(ed, 'spellcheck'), 'false', 'il controllo del browser è spento');

    // 1. Nessun dizionario: l'avviso, il dialogo con l'italiano in evidenza, «Scarica».
    await page.waitForSelector('.toast.spell-missing', { timeout: 10000 });
    await page.click('.toast.spell-missing button');
    await page.waitForSelector('.dictionaries-dialog[open] li.dict-wanted[data-dict="it_IT"]');
    await page.screenshot({ path: path.join(SHOTS, '1-dizionari.png') });
    await page.click('.dictionaries-dialog li[data-dict="it_IT"] [data-download]');
    await page.waitForSelector('.dictionaries-dialog li[data-dict="it_IT"] [data-remove]', { timeout: 10000 });
    assert.ok(fs.existsSync(path.join(DATA, 'dizionari', 'it_IT.dic')));
    await page.click('.dictionaries-dialog button[type="submit"]');
    log('senza dizionario: avviso, dialogo, scaricato');

    // 2. Le parole sbagliate sottolineate.
    const marked = () => page.locator(`${ed} .cs-misspelled`).allInnerTexts();
    await page.waitForFunction((ed) => document.querySelectorAll(`${ed} .cs-misspelled`).length === 2, ed, { timeout: 10000 });
    assert.deepStrictEqual(await marked(), ['mose', 'rifuggio']);
    await page.screenshot({ path: path.join(SHOTS, '2-sottolineate.png') });
    log('sottolineate «mose» e «rifuggio»');

    // 3. Tasto destro su «rifuggio»: il suggerimento la sostituisce.
    await page.click(`${ed} .cs-misspelled:text-is("rifuggio")`, { button: 'right' });
    await page.waitForSelector('.spell-menu .spell-suggestion');
    const sugg = await page.locator('.spell-menu .spell-suggestion').allInnerTexts();
    assert.ok(sugg.includes('rifugio'), sugg.join(','));
    await page.screenshot({ path: path.join(SHOTS, '3-menu.png') });
    await page.click('.spell-menu .spell-suggestion:text-is("rifugio")');
    await page.waitForFunction((ed) => document.querySelector(ed).textContent.includes('nel rifugio.'), ed);
    await page.waitForFunction((ed) => document.querySelectorAll(`${ed} .cs-misspelled`).length === 1, ed, { timeout: 10000 });
    log('suggerimento applicato');

    // 4. «Aggiungi al dizionario» su «mose»: non è più segnata, ed è tra le parole.
    await page.click(`${ed} .cs-misspelled:text-is("mose")`, { button: 'right' });
    await page.click('.spell-menu button:has-text("Aggiungi")');
    await page.waitForFunction((ed) => document.querySelectorAll(`${ed} .cs-misspelled`).length === 0, ed, { timeout: 10000 });
    const words = await page.evaluate(async () => (await (await fetch('/api/spell/words')).json()).words);
    assert.deepStrictEqual(words, ['mose']);
    log('«mose» aggiunta al dizionario personale');

    // 5. Una parola sbagliata scritta ora: segnata dopo una pausa (e dopo lo spazio).
    await page.click(`${ed} p`);
    await page.keyboard.press('End');
    await page.keyboard.type(' Poi tuti uscirono');
    await page.waitForFunction((ed) => [...document.querySelectorAll(`${ed} .cs-misspelled`)].some((e) => e.textContent === 'tuti'), ed, { timeout: 10000 });
    assert.deepStrictEqual(await marked(), ['tuti']);
    log('parola scritta: segnata');

    // 6. Vista → Controllo ortografico: spento, niente sottolineature; riacceso, tornano.
    await page.click('.menubar .menu-button:text-is("Vista")');
    await page.click('[data-action="toggle-spell"]');
    await page.waitForFunction((ed) => document.querySelectorAll(`${ed} .cs-misspelled`).length === 0, ed);
    await page.click('.menubar .menu-button:text-is("Vista")');
    await page.click('[data-action="toggle-spell"]');
    await page.waitForFunction((ed) => document.querySelectorAll(`${ed} .cs-misspelled`).length === 1, ed, { timeout: 10000 });
    log('interruttore del menu Vista');

    // Il testo salvato è quello scritto (le sottolineature non ci sono).
    await page.waitForFunction(async ([space, id]) => {
      const o = (await (await fetch(`/api/spaces/${space}/objects/${id}`)).json()).object;
      return o.body[0].content.map((s) => s.text).join('') === 'Il ghiaione si mose di notte nel rifugio. Poi tuti uscirono';
    }, [space, id], { timeout: 10000 });
    assert.strictEqual(await text(), 'Il ghiaione si mose di notte nel rifugio. Poi tuti uscirono');
    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    await page.screenshot({ path: path.join(SHOTS, 'errore.png') }).catch(() => {});
    console.log('ERRORE', e.message, errs);
    process.exitCode = 1;
  } finally {
    await browser.close(); srv.kill(); dictServer.close();
  }
})();
