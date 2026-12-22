// Prova nel browser: due paragrafi uniti non staccano i commenti. Con una riga vuota in mezzo
// (Canc sulla riga vuota, ← dopo la riga vuota) il paragrafo tiene il suo id; con due
// paragrafi pieni (Canc alla fine del primo) il commento del secondo si sposta sul primo.
// Uso: node web/e2e/unione-paragrafi.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'unione-data'); const PORT = 48071;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const ids = () => page.$$eval('.pane.active .cs-editor p', (ps) => ps.map((p) => [p.textContent, p.dataset.id]));
  const idOf = async (text) => (await ids()).find(([t]) => t === text)?.[1];
  // Il cursore all'inizio (o alla fine) del paragrafo con questo testo.
  const caret = async (text, atEnd) => {
    await page.waitForFunction((t) => [...document.querySelectorAll('.pane.active .cs-editor p')].some((x) => x.textContent === t), text, { timeout: 5000 })
      .catch(async () => { throw new Error(`paragrafo «${text}» non trovato: ${JSON.stringify(await ids())}`); });
    await caretNow(text, atEnd);
    // L'editor legge la selezione del browser all'evento «selectionchange»: un tasto premuto
    // subito agirebbe sulla selezione di prima.
    await sleep(150);
  };
  const caretNow = (text, atEnd) => page.evaluate(([text, atEnd]) => {
    const ed = document.querySelector('.pane.active .cs-editor');
    const p = [...ed.querySelectorAll('p')].find((x) => x.textContent === text);
    const r = document.createRange();
    r.selectNodeContents(p);
    r.collapse(!atEnd); ed.focus(); getSelection().removeAllRanges(); getSelection().addRange(r);
  }, [text, atEnd]);
  const comment = async (word, text) => {
    await page.evaluate((word) => {
      const ed = document.querySelector('.pane.active .cs-editor');
      for (const p of ed.querySelectorAll('p')) {
        const t = p.firstChild; const i = t ? t.textContent.indexOf(word) : -1;
        if (i < 0) continue;
        const r = document.createRange(); r.setStart(t, i); r.setEnd(t, i + word.length);
        ed.focus(); getSelection().removeAllRanges(); getSelection().addRange(r); return;
      }
      throw new Error(`non trovato: ${word}`);
    }, word);
    await sleep(150);
    await page.click('.pane.active .toolbar [data-key="comment"], .pane.active .toolbar button[title^="Commenta"]');
    await page.fill('#comment-dialog textarea', text); await page.click('#comment-dialog button[type=submit]');
    await page.waitForSelector(`#details .comment .comment-text:text-is("${text}")`);
  };
  const detached = (text) => page.locator('#details .comment', { has: page.locator(`.comment-text:text-is("${text}")`) }).evaluate((c) => c.classList.contains('detached'));
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'Racconti'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const r = page.locator('.space-row').first(); await r.hover(); await r.locator('.add-child').click();
    await page.fill('#new-object-dialog input[name=title]', 'Il rifugio'); await page.click('#new-object-dialog button[type=submit]');
    await page.waitForSelector('.tab.active .tab-title:text("Il rifugio")');
    await page.locator('.pane.active .cs-editor').click();
    await page.keyboard.type('Il fuoco era spento.'); await page.keyboard.press('Enter');
    await page.keyboard.press('Enter');
    await page.keyboard.type('Fuori nevicava.'); await page.keyboard.press('Enter');
    await page.keyboard.press('Enter');
    await page.keyboard.type('Anna aspettava.');
    await sleep(1200);
    await comment('nevicava', 'Quanto?');
    await comment('aspettava', 'Chi?');
    const neve = await idOf('Fuori nevicava.');
    const anna = await idOf('Anna aspettava.');

    // Canc sulla riga vuota prima di «Fuori nevicava.»: il paragrafo tiene il suo id.
    await caret('Fuori nevicava.', false);
    await page.keyboard.press('ArrowUp');
    await page.keyboard.press('Delete');
    await sleep(300);
    assert.strictEqual(await idOf('Fuori nevicava.'), neve, `Canc: ${JSON.stringify(await ids())}`);
    // ← all'inizio di «Anna aspettava.», dopo la riga vuota: lo stesso.
    await caret('Anna aspettava.', false);
    await page.keyboard.press('Backspace');
    await sleep(300);
    assert.strictEqual(await idOf('Anna aspettava.'), anna, `←: ${JSON.stringify(await ids())}`);
    await sleep(1500);
    assert.strictEqual(await detached('Quanto?'), false);
    assert.strictEqual(await detached('Chi?'), false);
    log('righe vuote tolte: i paragrafi tengono id e commenti');

    // Due paragrafi pieni: Canc alla fine del primo. Il commento del secondo resta attaccato.
    await caret('Fuori nevicava.', true);
    await page.keyboard.press('Delete');
    await page.waitForFunction(() => [...document.querySelectorAll('.pane.active .cs-editor p')].some((p) => p.textContent === 'Fuori nevicava.Anna aspettava.'));
    await sleep(2000);
    await page.reload();
    await page.waitForSelector('.pane.active .cs-editor:has-text("Anna aspettava")');
    await page.waitForSelector('#details .comment .comment-text:text-is("Chi?")');
    assert.strictEqual(await detached('Chi?'), false, 'il commento del secondo paragrafo è rimasto attaccato');
    log('paragrafi pieni uniti: il commento del secondo si è spostato sul primo');
    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    await page.screenshot({ path: path.join(SP, 'unione-errore.png') }).catch(() => {});
    console.log('ERRORE', e.message, errs);
    process.exitCode = 1;
  } finally {
    await browser.close(); srv.kill();
  }
})();
