// Prova nel browser del blocco tabella: il pulsante ▦ inserisce una tabella 3×3 con
// l'intestazione, si scrive nelle celle (Tab passa alla cella dopo), il menu ▦ dentro la
// tabella aggiunge una riga e toglie l'intestazione; dopo il ricaricamento la tabella è la
// stessa, e l'esportazione in Markdown e in HTML la scrive come tabella.
// Uso: node web/e2e/tabella.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'tabella-data'); const PORT = 48151;
const SHOTS = path.join(SP, 'tabella-shots');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  fs.mkdirSync(SHOTS, { recursive: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const cells = () => page.$$eval('.pane.active .cs-editor table tr', (rows) => rows.map((r) => [...r.children].map((c) => `${c.tagName === 'TH' ? '#' : ''}${c.textContent}`)));
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'Racconti'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const space = page.url().split('/s/')[1];
    const r = page.locator('.space-row').first(); await r.hover(); await r.locator('.add-child').click();
    await page.fill('#new-object-dialog input[name=title]', 'Gli orari'); await page.click('#new-object-dialog button[type=submit]');
    await page.waitForSelector('.tab.active .tab-title:text("Gli orari")');
    await page.locator('.pane.active .cs-editor').click();
    await page.keyboard.type('Le corriere per il rifugio:');
    await page.keyboard.press('Enter');

    // 1. ▦ inserisce la tabella; si scrive nelle celle con Tab.
    await page.click('.pane.active .toolbar [data-cmd="table"]');
    await page.waitForSelector('.pane.active .cs-editor table');
    for (const [i, t] of ['Partenza', 'Arrivo', 'Note', '7:10', '8:05', 'feriale', '13:40', '14:35', ''].entries()) {
      if (i) await page.keyboard.press('Tab');
      if (t) await page.keyboard.type(t);
    }
    assert.deepStrictEqual(await cells(), [['#Partenza', '#Arrivo', '#Note'], ['7:10', '8:05', 'feriale'], ['13:40', '14:35', '']]);
    await page.screenshot({ path: path.join(SHOTS, '1-tabella.png') });
    log('tabella inserita e scritta');

    // 2. Il menu ▦ dentro la tabella: una riga sotto, poi via l'intestazione e di nuovo.
    await page.click('.pane.active .toolbar [data-cmd="table"]');
    await page.waitForSelector('.tb-table-menu');
    await page.screenshot({ path: path.join(SHOTS, '2-menu.png') });
    await page.click('.tb-table-menu button:text-is("Riga sotto")');
    // Il cursore resta nella cella dov'era: si va nella riga nuova.
    await page.locator('.pane.active .cs-editor tr').nth(3).locator('td').first().click();
    await page.keyboard.type('18:20');
    assert.strictEqual((await cells()).length, 4);
    assert.deepStrictEqual((await cells())[3], ['18:20', '', ''], JSON.stringify(await cells()));
    await page.click('.pane.active .toolbar [data-cmd="table"]');
    await page.click('.tb-table-menu button:text-is("Prima riga d\'intestazione sì/no")');
    assert.strictEqual((await cells())[0][0], 'Partenza');
    await page.click('.pane.active .toolbar [data-cmd="table"]');
    await page.click('.tb-table-menu button:text-is("Prima riga d\'intestazione sì/no")');
    assert.strictEqual((await cells())[0][0], '#Partenza');
    log('menu ▦: riga aggiunta, intestazione tolta e rimessa');

    // 3. Salvata: dopo il ricaricamento è la stessa, e sul server è un blocco «table».
    await sleep(1500);
    const before = await cells();
    await page.reload();
    await page.locator('.row:has(.title:text-is("Gli orari"))').click();
    await page.waitForSelector('.pane.active .cs-editor table');
    assert.deepStrictEqual(await cells(), before);
    const id = await page.locator('.row[data-open]:has(.title:text-is("Gli orari"))').getAttribute('data-open');
    const obj = { id, o: await page.evaluate(async ([space, id]) => (await fetch(`/api/spaces/${space}/objects/${id}`)).json(), [space, id]) };
    const body = obj.o.body || obj.o.object?.body;
    assert.ok(body, JSON.stringify(obj.o).slice(0, 400));
    const table = body.find((b) => b.type === 'table');
    assert.ok(table?.header, JSON.stringify(body));
    assert.strictEqual(table.rows.length, 4);
    assert.ok(table.rows.flat().every((c) => c.id), 'ogni cella ha il suo id');
    log('tabella salvata e ricaricata');

    // 4. Esportazione.
    const exp = (format) => page.evaluate(async ([space, id, format]) =>
      (await fetch(`/api/spaces/${space}/objects/${id}/export?format=${format}&scope=single&untitled=&metadata=0&toc=0&exclude=&split=0`)).text(), [space, obj.id, format]);
    const md = await exp('md');
    assert.ok(md.includes('| Partenza | Arrivo | Note |'), md);
    assert.ok(/\|\s*-+\s*\|/.test(md), md);
    assert.ok(md.includes('| 7:10 | 8:05 | feriale |'), md);
    const html = await exp('html');
    assert.ok(/<th[^>]*>Partenza<\/th>/.test(html) && /<td[^>]*>18:20<\/td>/.test(html), html.slice(0, 2000));
    log('esportata in Markdown e in HTML');

    // 5. Un commento in una cella: resta attaccato, anche dopo il ricaricamento.
    await page.evaluate(() => {
      const td = [...document.querySelectorAll('.pane.active .cs-editor td')].find((c) => c.textContent === 'feriale');
      const r = document.createRange(); r.selectNodeContents(td.querySelector('p') || td);
      const ed = document.querySelector('.pane.active .cs-editor'); ed.focus(); getSelection().removeAllRanges(); getSelection().addRange(r);
    });
    await sleep(200);
    await page.click('.pane.active .toolbar [data-key="comment"], .pane.active .toolbar button[title^="Commenta"]');
    await page.fill('#comment-dialog textarea', 'Anche il sabato?'); await page.click('#comment-dialog button[type=submit]');
    const comment = page.locator('#details .comment', { has: page.locator('.comment-text:text-is("Anche il sabato?")') });
    await comment.waitFor();
    await sleep(1500);
    await page.reload();
    await page.locator('.row:has(.title:text-is("Gli orari"))').click();
    await comment.waitFor();
    assert.strictEqual(await comment.evaluate((c) => c.classList.contains('detached')), false);
    log('commento in una cella');

    // 6. ▦ «Elimina la tabella».
    await page.locator('.pane.active .cs-editor td', { hasText: 'feriale' }).click();
    await page.click('.pane.active .toolbar [data-cmd="table"]');
    await page.click('.tb-table-menu button:text-is("Elimina la tabella")');
    assert.strictEqual(await page.locator('.pane.active .cs-editor table').count(), 0);
    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    await page.screenshot({ path: path.join(SHOTS, 'errore.png') }).catch(() => {});
    console.log('ERRORE', e.message, errs);
    process.exitCode = 1;
  } finally {
    await browser.close(); srv.kill();
  }
})();
