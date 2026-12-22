// Prova nel browser del riordino: frecce ↑ ↓, trascinamento prima/dopo/dentro una riga e sulla
// riga dello spazio, ordine salvato nei file. Uso: node web/e2e/riordino.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'riordino-data'); const PORT = 47990;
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
  const row = (t) => page.locator('.tree .row', { has: page.locator(`.title:text-is("${t}")`) });
  const order = async (parent) => page.$$eval(parent ? `.children[data-children-of] ` : '[data-space-tree] > .tree > .node > .row .title', (n) => n.map((x) => x.textContent.trim()));
  const kids = (t) => row(t).locator('xpath=..').locator('.children > .tree > .node > .row .title').allTextContents();
  const roots = () => page.locator('[data-space-tree] > .tree > .node > .row .title').allTextContents();
  const settle = () => sleep(700);
  async function drag(from, toLocator, zone) {
    const a = await row(from).boundingBox(); const b = await toLocator.boundingBox();
    const y = zone === 'before' ? b.y + 3 : zone === 'after' ? b.y + b.height - 3 : b.y + b.height / 2;
    await page.mouse.move(a.x + 40, a.y + a.height / 2); await page.mouse.down();
    await page.mouse.move(b.x + 40, y, { steps: 8 }); await page.mouse.up(); await settle();
  }
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'Romanzi'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const create = async (title, parent) => {
      const r = parent ? row(parent) : page.locator('.space-row').first(); await r.hover(); await r.locator('.add-child').click();
      await page.selectOption('#new-object-dialog select[name=type]', parent ? 'capitolo' : 'appunto');
      await page.fill('#new-object-dialog input[name=title]', title); await page.click('#new-object-dialog button[type=submit]');
      await page.waitForSelector(`.tree .row .title:text-is("${title}")`);
    };
    await create('Neve'); for (const t of ['Uno', 'Due', 'Tre']) await create(t, 'Neve'); await create('B'); await create('A');
    const tabsBefore = await page.locator('.tab').count();
    log('iniziale — figli di Neve:', await kids('Neve'), '— primo livello:', await roots());

    await row('Tre').hover(); await row('Tre').locator('[data-move="up"]').click(); await settle();
    await row('Tre').hover(); await row('Tre').locator('[data-move="up"]').click(); await settle();
    log('Tre ↑ ↑:', await kids('Neve'));

    await drag('Uno', row('Due'), 'after');
    log('Uno trascinato dopo Due:', await kids('Neve'));

    await drag('A', row('Neve'), 'before');
    log('A trascinato prima di Neve:', await roots());

    await drag('B', row('Neve'), 'inside');
    log('B trascinato dentro Neve:', await kids('Neve'), '— primo livello:', await roots());

    await drag('Due', page.locator('.space-row').first(), 'inside');
    log('Due trascinato sullo spazio:', await roots());

    log('schede aperte dal trascinamento:', (await page.locator('.tab').count()) - tabsBefore);

    // Ordine salvato nei file.
    const sdir = path.join(DATA, 'spaces', userSpace(DATA));
    const objs = Object.fromEntries(fs.readdirSync(path.join(sdir, 'objects')).map((f) => { const o = JSON.parse(fs.readFileSync(path.join(sdir, 'objects', f))); return [o.id, o]; }));
    const name = (id) => objs[id] ? objs[id].fields.titolo : '?';
    const neve = Object.values(objs).find((o) => o.fields.titolo === 'Neve');
    const meta = JSON.parse(fs.readFileSync(path.join(sdir, 'space.json')));
    log('file di Neve, figli:', neve.rel.figli.map(name), '— space.json, root_order:', meta.root_order.map(name));
    await page.screenshot({ path: path.join(SP, 'riordino.png') });
  } catch (e) { console.error('ERRORE:', e.message); await page.screenshot({ path: path.join(SP, 'errore.png') }); process.exitCode = 1; }
  finally { if (errs.length) console.log('errori pagina:', errs); await browser.close(); srv.kill(); }
})();
