// Prova nel browser del menu ⋮ degli spazi: rinomina sul posto, elimina con conferma (il
// contenuto va nel cestino, la pagina passa a un altro spazio), ripristino che fa rinascere lo
// spazio. Uso: node web/e2e/elimina-spazio.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'elimina-spazio-data'); const PORT = 48005;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1300, height: 800 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const space = (name) => (name === 'Cestino' ? page.locator('li.space-trash') : page.locator('li.space', { has: page.locator(`.space-name:text-is("${name}")`) }));
  const row = (sp, t) => space(sp).locator('.tree .row', { has: page.locator(`.title:text-is("${t}")`) }).first();
  const spaceMenu = async (name, item) => {
    const r = space(name).locator('.space-row'); await r.hover(); await r.locator('[data-row-menu]').click();
    await page.click(`.row-popup button:text-is("${item}")`);
  };
  const names = () => page.locator('#left .space-name').allTextContents();
  const create = async (sp, title) => {
    const r = space(sp).locator('.space-row'); await r.hover(); await r.locator('.add-child').click();
    await page.fill('#new-object-dialog input[name=title]', title); await page.click('#new-object-dialog button[type=submit]');
    await page.waitForSelector(`.tab.active .tab-title:text("${title}")`);
  };
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'Altro'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const altro = page.url().split('/s/')[1];
    await page.click('.new-space-button');
    await page.fill('#new-space-dialog input[name=name]', 'Bozze'); await page.click('#new-space-dialog button[type=submit]');
    await space('Bozze').waitFor();
    const bozze = await space('Bozze').getAttribute('data-space-node');
    await create('Bozze', 'Prima'); await create('Bozze', 'Seconda');
    await page.locator('.pane.active .cs-editor').click(); await page.keyboard.type('Testo della seconda.'); await sleep(900);

    // Rinomina sul posto; il clic nel campo non apre o chiude lo spazio.
    await spaceMenu('Bozze', 'Rinomina');
    await page.fill('.space-row .row-rename', 'Racconti brevi'); await page.keyboard.press('Enter');
    await space('Racconti brevi').waitFor();
    log('spazi:', (await names()).join(' | '));
    assert.strictEqual(JSON.parse(fs.readFileSync(path.join(DATA, 'spaces', bozze, 'space.json'))).name, 'Racconti brevi');

    // Annulla nella conferma: non succede nulla.
    await spaceMenu('Racconti brevi', 'Elimina spazio…');
    await page.click('.confirm-dialog button[value=no]');
    assert.ok(fs.existsSync(path.join(DATA, 'spaces', bozze)));

    // Elimina: schede chiuse, spazio sparito, contenuto nel cestino, indirizzo su un altro spazio.
    await spaceMenu('Racconti brevi', 'Elimina spazio…');
    await page.click('.confirm-dialog button[value=yes]');
    await page.waitForSelector('.toast:has-text("eliminato: 2 elementi spostati nel cestino")');
    await page.waitForFunction(() => document.querySelectorAll('.tab').length === 0, null, { timeout: 5000 });
    await page.waitForFunction(() => ![...document.querySelectorAll('#left .space-name')].some((n) => n.textContent.includes('Racconti')));
    assert.deepStrictEqual(await names(), ['Altro', '🗑 Cestino']);
    assert.ok(!fs.existsSync(path.join(DATA, 'spaces', bozze)));
    assert.ok(page.url().endsWith(`/s/${altro}`), page.url());
    await space('Cestino').locator('.space-row').click();
    await row('Cestino', 'Seconda').waitFor();
    const note = await row('Cestino', 'Seconda').locator('.trash-note').textContent();
    log('nota:', note);
    // Il gruppo dello spazio eliminato: con il suo nome e «spazio eliminato».
    const group = space('Cestino').locator('.trash-group', { has: page.locator('.title:text-is("Seconda")') });
    const label = (await group.locator('.trash-group-name').textContent()).replace(/\s+/g, ' ').trim();
    log('gruppo:', label);
    assert.strictEqual(label, 'Racconti brevi spazio eliminato');
    // Il cestino non ha il menu degli spazi.
    assert.strictEqual(await space('Cestino').locator('.space-row [data-row-menu]').count(), 0);

    // Ripristino: lo spazio rinasce con nome e contenuto.
    await row('Cestino', 'Seconda').hover(); await row('Cestino', 'Seconda').locator('[data-row-menu]').click();
    await page.click('.row-popup button:text-is("Ripristina")');
    await space('Racconti brevi').waitFor();
    await row('Racconti brevi', 'Seconda').waitFor();
    log('dopo il ripristino:', (await names()).join(' | '));
    const f = path.join(DATA, 'spaces', bozze, 'objects');
    const testi = fs.readdirSync(f).map((x) => JSON.stringify(JSON.parse(fs.readFileSync(path.join(f, x))).body));
    assert.ok(testi.some((t) => t.includes('Testo della seconda.')));

    // Ricaricando, tutto è coerente.
    await page.reload(); await space('Racconti brevi').waitFor();

    // Due spazi nel cestino: «Svuota» di un gruppo elimina solo ciò che viene da lì.
    // (Preparazione con l'API: un elemento per spazio, nel cestino.)
    await page.evaluate(async () => {
      for (const li of document.querySelectorAll('#left li.space[data-space-node]:not(.space-trash)')) {
        const s = li.dataset.spaceNode;
        const r = await fetch(`/api/spaces/${s}/objects`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'capitolo', fields: { titolo: 'Da buttare' } }) });
        const id = (await r.json()).object.id;
        await fetch(`/api/spaces/${s}/objects/${id}/trash`, { method: 'POST' });
      }
    });
    if (await space('Cestino').locator('.tree-root').isHidden()) await space('Cestino').locator('.space-row').click();
    await page.waitForFunction(() => document.querySelectorAll('li.space-trash .trash-group').length === 2, null, { timeout: 10000 });
    await page.locator('#left').screenshot({ path: path.join(SP, 'cestino-gruppi.png') });
    const g = space('Cestino').locator('.trash-group', { has: page.locator('.trash-group-name:text-is("Racconti brevi")') });
    await g.locator('[data-trash-empty-space]').click();
    await page.click('.confirm-dialog button[value=yes]');
    await g.waitFor({ state: 'detached', timeout: 10000 });
    assert.strictEqual(await space('Cestino').locator('.trash-group').count(), 1);
    log('svuotato solo il gruppo di «Racconti brevi»');
    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error('ERRORE', e.message, errs); process.exitCode = 1;
    await page.screenshot({ path: path.join(SP, 'elimina-spazio.png') });
  } finally { await browser.close(); srv.kill(); }
})();
