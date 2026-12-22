// Prova nel browser del menu ⋮ e del cestino: rinomina sul posto, sposta nel cestino (con i
// figli), oggetto del cestino in sola lettura, ripristina, elimina definitivamente con
// conferma, svuota cestino. Uso: node web/e2e/cestino.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'cestino-data'); const PORT = 48003;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1300, height: 800 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const space = (name) => (name === "Cestino" ? page.locator("li.space-trash") : page.locator("li.space", { has: page.locator(`.space-name:text-is("${name}")`) }));
  const row = (sp, t) => space(sp).locator('.tree .row', { has: page.locator(`.title:text-is("${t}")`) }).first();
  const menu = async (sp, t, item) => {
    await row(sp, t).hover(); await row(sp, t).locator('[data-row-menu]').click();
    await page.click(`.row-popup button:text-is("${item}")`);
  };
  const create = async (type, title, parent) => {
    const r = parent ? row('Romanzi', parent) : space('Romanzi').locator('.space-row');
    await r.hover(); await r.locator('.add-child').click();
    await page.selectOption('#new-object-dialog select[name=type]', type);
    await page.fill('#new-object-dialog input[name=title]', title); await page.click('#new-object-dialog button[type=submit]');
    await page.waitForSelector(`.tab.active .tab-title:text("${title}")`);
  };
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    // La pagina iniziale non mostra il cestino tra gli spazi.
    assert.strictEqual(await page.locator('.space-list a').count(), 0);
    await page.fill('#space-name', 'Romanzi'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const spaces = await page.locator('#left .space-name').allTextContents();
    log('spazi:', spaces.join(' | '));
    assert.deepStrictEqual(spaces, ['Romanzi', '🗑 Cestino']);
    await create('libro', 'Neve'); await create('capitolo', 'Uno', 'Neve'); await create('capitolo', 'Due', 'Neve');
    await page.locator('.pane.active .cs-editor').click(); await page.keyboard.type('Testo del capitolo due.'); await sleep(900);

    // Rinomina sul posto.
    await menu('Romanzi', 'Due', 'Rinomina');
    await page.fill('.row-rename', 'Secondo'); await page.keyboard.press('Enter');
    await row('Romanzi', 'Secondo').waitFor();
    await page.waitForSelector('.tab-title:text("Secondo")');

    // Nel cestino, con i figli.
    await menu('Romanzi', 'Neve', 'Sposta nel cestino');
    await page.waitForSelector('.toast:has-text("spostato nel cestino")');
    await page.waitForFunction(() => document.querySelectorAll('.tab').length === 0, null, { timeout: 5000 });
    log(await page.textContent('.toast:last-child'));
    await space('Romanzi').locator('.tree-root .empty').waitFor();
    await space('Cestino').locator('.space-row').click();
    await row('Cestino', 'Neve').waitFor();
    const note = await row('Cestino', 'Neve').locator('.trash-note').textContent();
    log('nota:', note);
    assert.ok(/^con 2 figli · si elimina tra (30|29) giorni/.test(note), note);
    // Lo spazio di provenienza lo dice il gruppo.
    const group = space('Cestino').locator('.trash-group', { has: page.locator('.title:text-is("Neve")') });
    assert.strictEqual((await group.locator('.trash-group-name').textContent()).trim(), 'Romanzi');
    assert.ok(await space('Cestino').locator('[data-trash-empty]').isVisible());
    // Un oggetto nel cestino si legge soltanto.
    // L'albero ricorda i nodi aperti: Neve può essere già espanso.
    if (!(await row('Cestino', 'Secondo').isVisible())) await row('Cestino', 'Neve').locator('.twisty').click();
    await row('Cestino', 'Secondo').click();
    await page.waitForSelector('.pane.active .pane-banner:has-text("nel cestino")');
    assert.strictEqual(await page.getAttribute('.pane.active .cs-editor', 'contenteditable'), 'false');
    assert.ok(await page.locator('#details fieldset.details-body[disabled]').count() === 1);
    assert.strictEqual(await row('Cestino', 'Secondo').locator('[data-row-menu]').count(), 0, 'i figli non hanno il menu');
    await page.screenshot({ path: path.join(SP, 'cestino.png') });

    // Ripristina: torna dov'era, con i figli.
    await menu('Cestino', 'Neve', 'Ripristina');
    await row('Romanzi', 'Neve').waitFor();
    await space('Cestino').locator('.tree-root .empty:text("Il cestino è vuoto.")').waitFor();
    if (!(await row('Romanzi', 'Uno').isVisible().catch(() => false))) await row('Romanzi', 'Neve').locator('.twisty').click();
    await row('Romanzi', 'Uno').waitFor();
    assert.deepStrictEqual(await space('Romanzi').locator('[data-children-of] .row .title').allTextContents(), ['Uno', 'Secondo']);

    // Elimina definitivamente un figlio, con la conferma.
    await menu('Romanzi', 'Uno', 'Sposta nel cestino');
    await row('Cestino', 'Uno').waitFor();
    await menu('Cestino', 'Uno', 'Elimina definitivamente…');
    await page.click('.confirm-dialog button[value="no"]');
    assert.ok(await row('Cestino', 'Uno').isVisible(), 'annullato: resta');
    await menu('Cestino', 'Uno', 'Elimina definitivamente…');
    await page.click('.confirm-dialog button[value="yes"]');
    await space('Cestino').locator('.tree-root .empty').waitFor();

    // Svuota cestino.
    await menu('Romanzi', 'Neve', 'Sposta nel cestino');
    await row('Cestino', 'Neve').waitFor();
    await space('Cestino').locator('[data-trash-empty]').click();
    await page.click('.confirm-dialog button[value="yes"]');
    await page.waitForSelector('.toast:has-text("Cestino svuotato")');
    await space('Cestino').locator('.tree-root .empty').waitFor();
    const dir = path.join(DATA, 'spaces');
    const files = fs.readdirSync(dir).flatMap((s) => { const o = path.join(dir, s, 'objects'); return fs.existsSync(o) ? fs.readdirSync(o) : []; });
    assert.deepStrictEqual(files, [], 'nessun file rimasto');
    const errToasts = await page.locator('.toast-error').allTextContents();
    assert.deepStrictEqual(errToasts, [], 'nessun messaggio di errore');
    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error('ERRORE', e.message, errs); process.exitCode = 1;
    await page.screenshot({ path: path.join(SP, 'cestino.png') });
  } finally { await browser.close(); srv.kill(); }
})();
