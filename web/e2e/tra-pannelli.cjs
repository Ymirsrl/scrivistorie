// Prova nel browser del trascinamento di testo tra due pannelli: spostamento (senza tasti),
// copia (Ctrl), più paragrafi insieme, e lo stesso oggetto aperto in due pannelli. Controlla
// sia gli editor sia i file salvati. Uso: node web/e2e/tra-pannelli.cjs <cartella-temporanea> target/debug/scrivistorie
//
// Il trascinamento è emulato con DragEvent sintetici (Playwright non trascina il testo
// selezionato tra editor), ma passa per gli stessi gestori di un trascinamento vero.
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'tra-pannelli-data'); const PORT = 47991;
// La cartella dello spazio creato dalla prova (non quella del cestino).
const userSpace = (data) => require('fs').readdirSync(require('path').join(data, 'spaces'))
  .find((d) => !/"kind": "trash"/.test(require('fs').readFileSync(require('path').join(data, 'spaces', d, 'space.json'), 'utf8')));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1400, height: 800 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));

  // Testo dei file salvati, per titolo: paragrafi separati da " | ".
  const files = () => {
    const out = {}; const ids = {};
    const dir = path.join(DATA, 'spaces', userSpace(DATA), 'objects');
    for (const f of fs.readdirSync(dir)) {
      const o = JSON.parse(fs.readFileSync(path.join(dir, f)));
      out[o.fields.titolo] = (o.body || []).map((b) => (b.content || []).map((s) => s.text || '').join('')).join(' | ');
      ids[o.fields.titolo] = (o.body || []).map((b) => b.id);
    }
    return { text: out, ids };
  };
  const editors = () => page.$$eval('.pane .cs-editor', (eds) => eds.map((e) => [...e.querySelectorAll('p')].map((p) => p.textContent).join(' | ')));

  // Seleziona in un editor da `start` (testo cercato) a `end` incluso, poi trascina sul punto
  // finale dell'ultimo paragrafo dell'editor di destinazione.
  const drag = (src, dst, start, end, ctrl) => page.evaluate(async ({ src, dst, start, end, ctrl }) => {
    const eds = document.querySelectorAll('.pane .cs-editor');
    const a = eds[src]; const b = eds[dst];
    // `end` si cerca dopo `start`, anche in un paragrafo successivo.
    const nodes = [...a.querySelectorAll('p')].map((p) => p.firstChild).filter(Boolean);
    const find = (s, after) => {
      for (const t of nodes) {
        if (after && t !== after[0] && (after[0].compareDocumentPosition(t) & Node.DOCUMENT_POSITION_PRECEDING)) continue;
        const i = t.textContent.indexOf(s, after && t === after[0] ? after[1] : 0);
        if (i >= 0) return [t, after ? i + s.length : i];
      }
      throw new Error(`testo non trovato: ${s}`);
    };
    const rg = document.createRange(); const s0 = find(start); rg.setStart(...s0); rg.setEnd(...find(end, s0));
    a.focus(); getSelection().removeAllRanges(); getSelection().addRange(rg);
    await new Promise((r) => setTimeout(r, 100));
    const dt = new DataTransfer(); const r1 = rg.getBoundingClientRect();
    const from = rg.startContainer.parentElement;
    from.dispatchEvent(new DragEvent('dragstart', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: r1.x + 3, clientY: r1.y + 3, ctrlKey: ctrl }));
    // Alla fine dell'ultima riga dell'ultimo paragrafo (il paragrafo può andare a capo).
    const ps = b.querySelectorAll('p'); const target = ps[ps.length - 1];
    const tr = document.createRange(); tr.selectNodeContents(target); const lines = tr.getClientRects(); const r2 = lines[lines.length - 1];
    const at = { bubbles: true, cancelable: true, dataTransfer: dt, clientX: r2.right + 4, clientY: r2.y + r2.height / 2, ctrlKey: ctrl };
    target.dispatchEvent(new DragEvent('dragenter', at)); target.dispatchEvent(new DragEvent('dragover', at));
    target.dispatchEvent(new DragEvent('drop', at));
    from.dispatchEvent(new DragEvent('dragend', { bubbles: true, dataTransfer: dt }));
    await new Promise((r) => setTimeout(r, 200));
  }, { src, dst, start, end, ctrl: !!ctrl });

  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'S'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    for (const [t, txt] of [['A', 'Prima frase di A. Seconda frase di A.'], ['B', 'Testo di B.']]) {
      const r = page.locator('.space-row').first(); await r.hover(); await r.locator('.add-child').click();
      await page.fill('#new-object-dialog input[name=title]', t); await page.click('#new-object-dialog button[type=submit]');
      await page.waitForSelector(`.tab.active .tab-title:text("${t}")`);
      await page.locator('.pane.active .cs-editor').click(); await page.keyboard.type(txt);
      if (t === 'A') { await page.keyboard.press('Enter'); await page.keyboard.type('Terzo paragrafo di A.'); }
    }
    await page.click('.tree .row .title:text-is("A")');
    await page.click('.tree .row .title:text-is("B")', { modifiers: ['Control'] });
    await page.waitForFunction(() => document.querySelectorAll('.pane .cs-editor').length === 2);
    await sleep(1200);

    // 1. Spostamento: la frase lascia A e arriva in B.
    await drag(0, 1, 'Seconda', 'di A.');
    await sleep(1500);
    log('spostamento:', await editors());
    // Lo spazio prima di "Seconda" non era selezionato e resta in A.
    const A = 'Prima frase di A.  | Terzo paragrafo di A.';
    assert.deepStrictEqual(await editors(), [A, 'Testo di B.Seconda frase di A.']);
    assert.strictEqual(files().text.B, 'Testo di B.Seconda frase di A.');
    assert.strictEqual(files().text.A, A);

    // 2. Copia con Ctrl: B riceve il testo, A resta com'è.
    await drag(0, 1, 'Prima', 'di A.', true);
    await sleep(1500);
    log('copia:', await editors());
    assert.strictEqual(files().text.A, A);
    assert.strictEqual(files().text.B, 'Testo di B.Seconda frase di A.Prima frase di A.');

    // 3. Due paragrafi interi copiati: in B nascono blocchi con id nuovi.
    await drag(0, 1, 'Prima', 'paragrafo di A.', true);
    await sleep(1500);
    const f3 = files();
    log('due paragrafi:', f3.text.B);
    assert.strictEqual(f3.text.B, 'Testo di B.Seconda frase di A.Prima frase di A.Prima frase di A.  | Terzo paragrafo di A.');
    assert.strictEqual(f3.text.A, A);
    assert.ok(f3.ids.B.every((id) => !f3.ids.A.includes(id)), 'gli id dei blocchi copiati devono essere nuovi');
    assert.strictEqual(new Set(f3.ids.B).size, f3.ids.B.length);

    // 4. Lo stesso oggetto in due pannelli: lo spostamento avviene dentro il documento.
    await page.locator('.pane').nth(1).click();
    await page.click('.tree .row .title:text-is("A")');
    await page.waitForFunction(() => [...document.querySelectorAll('.pane .tab.active .tab-title')].every((t) => t.textContent.includes('A')));
    await sleep(800);
    await drag(0, 1, 'Prima', 'di A.');
    await sleep(1500);
    log('stesso oggetto:', await editors(), '— file:', files().text.A);
    assert.strictEqual(files().text.A, '  | Terzo paragrafo di A.Prima frase di A.');
    const [l, r] = await editors(); assert.strictEqual(l, r, 'i due pannelli mostrano lo stesso testo');

    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error('ERRORE', e.message, errs); process.exitCode = 1;
    await page.screenshot({ path: path.join(SP, 'tra-pannelli.png') });
  } finally { await browser.close(); srv.kill(); }
})();
