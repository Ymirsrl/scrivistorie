// Prova nel browser dei commenti: commento su un paragrafo appena scritto, risposte nel
// thread, commento "staccato" quando il paragrafo sparisce, commenti che seguono l'oggetto nel
// cestino e quando si elimina e ripristina lo spazio, conferma con il dialogo dell'app.
// Uso: node web/e2e/commenti.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'commenti-data'); const PORT = 48011;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  page.on('dialog', (d) => { errs.push(`dialogo del browser: ${d.message()}`); d.dismiss(); });
  const comments = () => page.$$eval('#details .comment', (cs) => cs.map((c) => ({
    text: c.querySelector('.comment-text').textContent.trim(),
    depth: parseFloat(c.style.marginLeft) || 0,
    detached: c.classList.contains('detached'),
  })));
  // Seleziona `word` nell'editor attivo e commenta.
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
  };
  const reply = async (of, text) => {
    await page.locator('#details .comment', { has: page.locator(`.comment-text:text-is("${of}")`) }).locator('[data-action="comment-reply"]').click();
    await page.fill('#comment-dialog textarea', text); await page.click('#comment-dialog button[type=submit]');
  };
  const waitComments = (n) => page.waitForFunction((n) => document.querySelectorAll('#details .comment').length === n, n, { timeout: 5000 });
  const space = (name) => (name === 'Cestino' ? page.locator('li.space-trash') : page.locator('li.space', { has: page.locator(`.space-name:text-is("${name}")`) }));
  const menu = async (row, item) => { await row.hover(); await row.locator('[data-row-menu]').click(); await page.click(`.row-popup button:text-is("${item}")`); };
  const step = (s) => log(s);
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'Racconti'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const r = page.locator('.space-row').first(); await r.hover(); await r.locator('.add-child').click();
    await page.fill('#new-object-dialog input[name=title]', 'Il rifugio'); await page.click('#new-object-dialog button[type=submit]');
    await page.waitForSelector('.tab.active .tab-title:text("Il rifugio")');
    await page.locator('.pane.active .cs-editor').click();
    await page.keyboard.type('Quando Anna entrò, il fuoco era spento.'); await page.keyboard.press('Enter');
    await page.keyboard.type('Fuori nevicava da ore.');

    step('1. commento subito, sul paragrafo appena scritto (non ancora salvato)');
    await comment('nevicava', 'Troppo generico');
    await waitComments(1);
    assert.ok(await page.isHidden('#comment-dialog'), 'il dialogo resta aperto: ' + (await page.textContent('#comment-dialog .dialog-error')));

    step('2. un commento sul primo paragrafo e risposte: il thread resta unito');
    await comment('Anna', 'Nome provvisorio');
    await waitComments(2);
    await reply('Nome provvisorio', 'Va bene così');
    await waitComments(3);
    await reply('Troppo generico', 'Concordo');
    await waitComments(4);
    log('ordine:', JSON.stringify(await comments()));
    assert.deepStrictEqual((await comments()).map((c) => [c.text, c.depth]),
      [['Nome provvisorio', 0], ['Va bene così', 1], ['Troppo generico', 0], ['Concordo', 1]]);

    step('2b. il testo commentato è evidenziato; si ritrova dopo una modifica; clic nei due sensi');
    const marks = () => page.$$eval('.pane.active .cs-editor .cs-comment-mark', (ms) => ms.map((m) => m.textContent));
    await page.waitForFunction(() => document.querySelectorAll('.pane.active .cs-editor .cs-comment-mark').length === 2);
    assert.deepStrictEqual(await marks(), ['Anna', 'nevicava']);
    // Testo aggiunto all'inizio del paragrafo: l'evidenziazione segue la parola.
    await page.locator('.pane.active .cs-editor p').first().click({ position: { x: 3, y: 5 } });
    await page.keyboard.press('Home');
    await page.keyboard.type('Era notte. ');
    await sleep(100);
    log('dopo la modifica:', await marks(), await page.$$eval('.pane.active .cs-editor p', (ps) => ps.map((p) => p.innerHTML)));
    assert.deepStrictEqual(await marks(), ['Anna', 'nevicava']);
    // Clic sul commento nel pannello: il testo si seleziona.
    await page.locator('#details .comment .comment-text:text-is("Nome provvisorio")').click();
    await sleep(300);
    assert.strictEqual(await page.evaluate(() => getSelection().toString()), 'Anna');
    // Clic sul testo evidenziato: il commento lampeggia nel pannello.
    await page.locator('.pane.active .cs-editor .cs-comment-mark:text-is("nevicava")').click();
    await page.waitForSelector('#details .comment.cs-flash .comment-text:text-is("Troppo generico")');
    // Un commento risolto non si evidenzia più; riaperto, sì.
    const card = (t) => page.locator('#details .comment', { has: page.locator(`.comment-text:text-is("${t}")`) });
    await card('Nome provvisorio').locator('button:text-is("Risolvi")').click();
    await page.waitForFunction(() => document.querySelectorAll('.pane.active .cs-editor .cs-comment-mark').length === 1);
    assert.deepStrictEqual(await marks(), ['nevicava']);
    await card('Nome provvisorio').locator('button:text-is("Riapri")').click();
    await page.waitForFunction(() => document.querySelectorAll('.pane.active .cs-editor .cs-comment-mark').length === 2);
    await sleep(1500);

    step('3. il secondo paragrafo sparisce: i suoi commenti restano, come staccati');
    await page.evaluate(() => {
      const ed = document.querySelector('.pane.active .cs-editor'); const p = ed.querySelectorAll('p')[1];
      const r = document.createRange(); r.selectNodeContents(p); ed.focus(); getSelection().removeAllRanges(); getSelection().addRange(r);
    });
    await page.keyboard.press('Backspace'); await page.keyboard.press('Backspace');
    await sleep(1800);
    await page.waitForFunction(() => document.querySelectorAll('#details .comment.detached').length === 2, null, { timeout: 5000 });
    log('dopo:', JSON.stringify(await comments()));

    step('4. elimina con il dialogo dell\'app (non quello del browser)');
    await page.locator('#details .comment', { has: page.locator('.comment-text:text-is("Troppo generico")') }).locator('button:text-is("Elimina")').click();
    await page.click('.confirm-dialog button[value=yes]');
    await waitComments(2);

    step('5. nel cestino il commento va con l\'oggetto, e torna col ripristino');
    const row = page.locator('li.space .tree .row', { has: page.locator('.title:text-is("Il rifugio")') }).first();
    await menu(row, 'Sposta nel cestino');
    await page.waitForSelector('.toast:has-text("spostato nel cestino")');
    const spaceDir = fs.readdirSync(path.join(DATA, 'spaces')).find((d) => fs.readFileSync(path.join(DATA, 'spaces', d, 'space.json'), 'utf8').includes('"name": "Racconti"'));
    const left = fs.readdirSync(path.join(DATA, 'spaces', spaceDir, 'objects'));
    log('rimasti nello spazio:', left.length);
    assert.strictEqual(left.length, 0, 'i file dei commenti sono rimasti nello spazio');
    await space('Cestino').locator('.space-row').click();
    const trow = page.locator('li.space-trash .tree .row', { has: page.locator('.title:text-is("Il rifugio")') }).first();
    await trow.click(); await waitComments(2);
    assert.strictEqual(await page.locator('#details .comment [data-action="comment-reply"]').count(), 0, 'nel cestino niente Rispondi');
    await menu(trow, 'Ripristina');
    await page.waitForSelector('.toast:has-text("ripristinato")');
    await row.click(); await waitComments(2);

    step('6. elimina lo spazio e ripristina: i commenti ci sono ancora');
    const sr = space('Racconti').locator('.space-row');
    await menu(sr, 'Elimina spazio…'); await page.click('.confirm-dialog button[value=yes]');
    await page.waitForSelector('.toast:has-text("Spazio «Racconti» eliminato")');
    await space('Cestino').locator('.tree .row', { has: page.locator('.title:text-is("Il rifugio")') }).first().waitFor();
    await menu(space('Cestino').locator('.tree .row', { has: page.locator('.title:text-is("Il rifugio")') }).first(), 'Ripristina');
    await space('Racconti').waitFor();
    await space('Racconti').locator('.tree .row', { has: page.locator('.title:text-is("Il rifugio")') }).first().click();
    await waitComments(2);

    step('7. eliminato l\'ultimo spazio, la pagina resta sul cestino; la pagina iniziale lo mostra');
    const sr2 = space('Racconti').locator('.space-row');
    await menu(sr2, 'Elimina spazio…'); await page.click('.confirm-dialog button[value=yes]');
    await page.waitForSelector('.toast:has-text("Spazio «Racconti» eliminato")');
    await space('Cestino').locator('.tree .row', { has: page.locator('.title:text-is("Il rifugio")') }).first().waitFor();
    assert.ok(/\/s\//.test(page.url()));
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    assert.ok((await page.textContent('.home-trash')).includes('1 elemento'));
    await page.click('.home-trash a'); await page.waitForURL(/\/s\//);
    await space('Cestino').locator('.tree .row', { has: page.locator('.title:text-is("Il rifugio")') }).first().waitFor();

    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error('ERRORE', e.message, errs); process.exitCode = 1;
    await page.screenshot({ path: path.join(SP, 'commenti.png') });
  } finally { await browser.close(); srv.kill(); }
})();
