// Prova nel browser di «Cerca e sostituisci»: Ctrl+H, opzioni (Aa, parola intera, regex con i
// gruppi), sostituisci uno, sostituisci tutti, Annulla in un passo, salvataggio; in modalità
// revisione le sostituzioni diventano proposte.
// Uso: node web/e2e/sostituisci.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'sostituisci-data'); const PORT = 48093; const BASE = `http://127.0.0.1:${PORT}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], { stdio: 'ignore' }); await sleep(1200);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const api = (method, url, body) => page.evaluate(async ([m, u, b]) => {
    const r = await fetch(u, { method: m, headers: { 'Content-Type': 'application/json' }, body: b ? JSON.stringify(b) : undefined });
    return r.json().catch(() => null);
  }, [method, url, body]);
  const file = (sp, id) => JSON.parse(fs.readFileSync(path.join(DATA, 'spaces', sp, 'objects', `${id}.json`), 'utf8'));
  const text = (sp, id) => file(sp, id).body.map((b) => (b.content || []).map((s) => s.text || '').join('')).join('\n');
  const count = () => page.textContent('.pane.active .find-count');
  try {
    await page.goto(`${BASE}/?token=t`);
    const sp = (await api('POST', '/api/spaces', { name: 'Prove' })).id;
    const id = (await api('POST', `/api/spaces/${sp}/objects`, { type: 'capitolo', fields: { titolo: 'Neve' }, body: [
      { id: '01a1a240-0000-7000-8000-0000000000c1', type: 'paragraph', content: [{ text: 'La Città dormiva. La città era bianca, ' }, { text: 'città', marks: ['em'] }, { text: ' di neve.' }] },
      { id: '01a1a240-0000-7000-8000-0000000000c2', type: 'paragraph', content: [{ text: 'Cittadella, 12/2024 e 03/1999.' }] },
    ] })).object.id;
    await page.goto(`${BASE}/s/${sp}`);
    await page.click('.tree .row .title:text("Neve")');
    const ed = page.locator('.pane.active .cs-editor');
    await ed.waitFor();
    await ed.click();

    // Ctrl+H: la barra con la riga della sostituzione.
    await page.keyboard.press('Control+h');
    await page.waitForSelector('.pane.active .find-replace-row:not([hidden])');
    const find = page.locator('.pane.active .find-bar input[type=search]');
    const repl = page.locator('.pane.active .find-replace-input');
    await find.fill('città');
    await page.waitForFunction(() => document.querySelector('.pane.active .find-count').textContent.endsWith('di 4'));
    log('senza opzioni:', await count());
    await page.click('.pane.active .find-opt[data-opt="parola"]');
    await page.waitForFunction(() => document.querySelector('.pane.active .find-count').textContent.endsWith('di 3'));
    await page.click('.pane.active .find-opt[data-opt="caso"]');
    await page.waitForFunction(() => document.querySelector('.pane.active .find-count').textContent.endsWith('di 2'));
    log('Aa e parola intera:', await count());
    // Sostituisci uno (Invio nel campo della sostituzione): quello evidenziato, poi il successivo.
    await repl.fill('valle');
    await repl.press('Enter');
    await page.waitForFunction(() => document.querySelector('.pane.active .find-count').textContent.endsWith('di 1'));
    // Tutti.
    await page.click('.pane.active .find-text-btn:text("Tutti")');
    await page.waitForFunction(() => document.querySelector('.pane.active .find-count').textContent.includes('sostituit'));
    await sleep(1200);
    assert.strictEqual(text(sp, id).split('\n')[0], 'La Città dormiva. La valle era bianca, valle di neve.');
    assert.deepStrictEqual(file(sp, id).body[0].content.find((s) => (s.marks || []).includes('em')).text, 'valle', 'il corsivo resta');
    log('sostituiti:', text(sp, id).split('\n')[0]);
    // Annulla: un passo per «Tutti».
    await ed.click();
    await page.keyboard.press('Control+z');
    await sleep(1200);
    assert.ok(text(sp, id).startsWith('La Città dormiva. La valle era bianca, città di neve.'), text(sp, id));
    log('annullato «Tutti» in un passo');

    // Regex con i gruppi: 12/2024 → 2024-12.
    await page.keyboard.press('Control+h');
    await page.click('.pane.active .find-opt[data-opt="caso"]');
    await page.click('.pane.active .find-opt[data-opt="parola"]');
    await page.click('.pane.active .find-opt[data-opt="regex"]');
    await find.fill('(\\d{2})/(\\d{4})');
    // Subito «Tutti», senza aspettare il conteggio: si cerca prima il testo appena scritto.
    await repl.fill('$2-$1');
    await page.click('.pane.active .find-text-btn:text("Tutti")');
    await sleep(1200);
    assert.strictEqual(text(sp, id).split('\n')[1], 'Cittadella, 2024-12 e 1999-03.');
    // Un'espressione sbagliata: il messaggio al posto del conteggio.
    await find.fill('(\\d');
    await page.waitForFunction(() => /non valida/.test(document.querySelector('.pane.active .find-count').textContent));
    log('regex:', text(sp, id).split('\n')[1], '· errore:', (await count()).slice(0, 40));
    await page.click('.pane.active .find-opt[data-opt="regex"]');

    // Modalità revisione: la sostituzione resta nell'editor e diventa una proposta.
    await page.click('.pane.active .find-btn[title^="Chiudi"]');
    await page.click('.pane.active [data-cmd="suggest"]');
    await page.waitForSelector('.pane-banner:has-text("Modalità revisione")');
    await ed.click();
    await page.keyboard.press('Control+h');
    await find.fill('bianca');
    await repl.fill('candida');
    await page.click('.pane.active .find-text-btn:text("Tutti")');
    await page.click('.pane-banner [data-send-suggestions]');
    await page.waitForSelector('.cs-suggestion-modifica');
    assert.ok(text(sp, id).includes('bianca'), 'il testo non cambia prima della decisione');
    log('in revisione: proposta, testo invariato');

    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    await page.screenshot({ path: path.join(SP, 'sostituisci-errore.png') }).catch(() => {});
    console.error('ERRORE', e.message, errs);
    process.exitCode = 1;
  } finally {
    await browser.close();
    srv.kill();
  }
})();
