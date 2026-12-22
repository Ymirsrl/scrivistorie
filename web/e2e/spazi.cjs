// Prova nel browser: più spazi aperti nell'albero, oggetti di spazi diversi affiancati,
// divisione verticale e ridimensionamento, disposizione ricordata, creazione dopo un riavvio
// con token diverso. Uso: node web/e2e/spazi.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'spazi-data'); const PORT = 47950;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const start = (token) => spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', token], { stdio: 'ignore' });
const log = (...a) => console.log('•', ...a);
(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  let srv = start('tok1'); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1400, height: 850 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const create = async (space, type, title, parentRow) => {
    if (parentRow) {
      const r = page.locator('.tree .row', { hasText: parentRow }).first(); await r.hover(); await r.locator('.add-child').click();
    } else {
      const r = page.locator('.space-row', { hasText: space }).first(); await r.hover(); await r.locator('.add-child').click();
    }
    await page.selectOption('#new-object-dialog select[name=type]', type);
    await page.fill('#new-object-dialog input[name=title]', title);
    await page.click('#new-object-dialog button[type=submit]');
    await page.waitForSelector(`.tree .row .title:text("${title}")`, { timeout: 5000 });
  };
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=tok1`);
    await page.fill('#space-name', 'Romanzi'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    await page.waitForSelector('.space-row .space-name:text("Romanzi")');
    await create('Romanzi', 'progetto', 'Neve');
    await create('Romanzi', 'capitolo', 'Il ritorno', 'Neve');
    log('il capitolo compare subito sotto Neve');

    await page.click('.new-space-button');
    await page.fill('#new-space-dialog input[name=name]', 'Racconti');
    await page.click('#new-space-dialog button[type=submit]');
    await page.waitForSelector('.space-row .space-name:text("Racconti")');
    await create('Racconti', 'racconto', 'Il faro');
    const visibleTrees = await page.$$eval('.tree-root[data-space-tree]:not([hidden])', (n) => n.length);
    log('spazi aperti insieme nell\'albero:', visibleTrees, '— titoli visibili:', (await page.$$eval('.tree .row .title', (n) => n.map((x) => x.textContent.trim()))).join(', '));

    // Oggetti di spazi diversi affiancati.
    await page.click('.tree .row .title:text("Il ritorno")');
    await page.locator('.pane.active .cs-editor').click();
    await page.keyboard.type('Neve sul paese.');
    await page.click('.tree .row .title:text("Il faro")', { modifiers: ['Control'] });
    await page.waitForFunction(() => document.querySelectorAll('.pane .cs-editor').length === 2);
    await page.locator('.pane.active .cs-editor').click();
    await page.keyboard.type('Il faro sulla scogliera.');
    await page.waitForFunction(() => [...document.querySelectorAll('.pane-status')].every((s) => s.dataset.status === 'saved'), null, { timeout: 8000 });
    const tabs = await page.$$eval('.pane', (ps) => ps.map((p) => p.querySelector('.tab.active').textContent.replace('×', '').trim()));
    log('pannelli affiancati:', tabs);

    // Divisione verticale e ridimensionamento.
    await page.locator('.pane').nth(0).locator('.pane-button[title="Dividi sotto"]').click();
    await page.waitForFunction(() => document.querySelectorAll('.pane').length === 3 && document.querySelector('.split-col'));
    const before = await page.locator('.pane').nth(0).boundingBox();
    const div = await page.locator('.divider-row').first().boundingBox();
    const cx = div.x + div.width / 2; await page.mouse.move(cx, div.y + 200); await page.mouse.down(); await page.mouse.move(cx + 150, div.y + 200, { steps: 5 }); await page.mouse.up();
    const after = await page.locator('.pane').nth(0).boundingBox();
    log(`divisione verticale: 3 pannelli; larghezza della colonna sinistra dei pannelli ${Math.round(before.width)} → ${Math.round(after.width)} px`);
    await page.screenshot({ path: path.join(SP, 'spazi.png') });

    // Dopo il ricaricamento: spazi aperti, pannelli e divisioni restano.
    await page.reload();
    await page.waitForFunction(() => document.querySelectorAll('.pane .cs-editor').length === 3, null, { timeout: 8000 });
    await page.waitForSelector('.tree .row .title:text("Il faro")');
    log('dopo il ricaricamento: pannelli', await page.locator('.pane').count(), '— divisione verticale', await page.locator('.split-col').count(), '— spazi aperti', await page.$$eval('.tree-root[data-space-tree]:not([hidden])', (n) => n.length));

    const files = [];
    for (const d of fs.readdirSync(path.join(DATA, 'spaces'))) for (const f of fs.readdirSync(path.join(DATA, 'spaces', d, 'objects'))) {
      const o = JSON.parse(fs.readFileSync(path.join(DATA, 'spaces', d, 'objects', f)));
      if (o.body && o.body.length) files.push(`${o.fields.titolo}: ${o.body.map((b) => b.content.map((s) => s.text).join('')).join(' ')}`);
    }
    log('testi su disco:', files);

    // Il server riparte con un altro token mentre la pagina è aperta.
    srv.kill(); await sleep(500); srv = start('tok2'); await sleep(1000);
    const r = page.locator('.space-row', { hasText: 'Romanzi' }).first(); await r.hover(); await r.locator('.add-child').click();
    await page.fill('#new-object-dialog input[name=title]', 'Dopo il riavvio');
    await page.click('#new-object-dialog button[type=submit]');
    await page.waitForSelector('#new-object-dialog .dialog-error:not([hidden])', { timeout: 5000 });
    log('errore nel dialogo:', (await page.textContent('#new-object-dialog .dialog-error')).trim());
  } catch (e) { console.error('ERRORE:', e.message); await page.screenshot({ path: path.join(SP, 'errore.png') }); process.exitCode = 1; }
  finally { if (errs.length) console.log('errori pagina:', errs); await browser.close(); srv.kill(); }
})();
