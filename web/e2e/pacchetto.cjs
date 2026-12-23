// Prova nel browser: schede ricordate per spazio (e scartate quelle di spazi che non ci sono),
// pacchetto Scrivistorie esportato in chiaro da uno spazio cifrato e importato in uno in
// chiaro, tag tra alias e categorie nelle proprietà.
// Uso: node web/e2e/pacchetto.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'pacchetto-data'); const PORT = 48032;
const CONF = path.join(SP, 'pacchetto-config');
const SHOTS = path.join(SP, 'pacchetto-shots');
const PASSWORD = 'una frase lunga per provare';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

function grepFiles(dir, needle) {
  const out = [];
  const walk = (d) => {
    for (const e of fs.readdirSync(d, { withFileTypes: true })) {
      const p = path.join(d, e.name);
      if (e.isDirectory()) walk(p);
      else if (fs.readFileSync(p).includes(needle)) out.push(path.relative(DATA, p));
    }
  };
  walk(dir);
  return out;
}

(async () => {
  for (const d of [DATA, CONF]) fs.rmSync(d, { recursive: true, force: true });
  fs.mkdirSync(SHOTS, { recursive: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't'], { stdio: 'ignore', env: { ...process.env, XDG_CONFIG_HOME: CONF } });
  await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1300, height: 800 }, acceptDownloads: true });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const shot = (n) => page.screenshot({ path: path.join(SHOTS, `${n}.png`) });
  const space = (id) => page.locator(`li.space[data-space-node="${id}"]`);
  const spaceByName = (name) => page.locator('li.space', { has: page.locator(`.space-name:text-is("${name}")`) });
  const spaceMenu = async (id, item) => {
    const r = space(id).locator('.space-row'); await r.hover(); await r.locator('[data-row-menu]').click();
    await page.click(`.row-popup button:text-is("${item}")`);
  };
  const create = async (id, title, type) => {
    const r = space(id).locator('.space-row'); await r.hover(); await r.locator('.add-child').click();
    if (type) await page.selectOption('#new-object-dialog select[name=type]', type).catch(() => {});
    await page.fill('#new-object-dialog input[name=title]', title); await page.click('#new-object-dialog button[type=submit]');
    await page.waitForSelector(`.tab.active .tab-title:text("${title}")`);
  };
  const tabTitles = () => page.locator('.tab .tab-title').allTextContents();
  const errorToasts = () => page.locator('.toast.error, .toast-error').allTextContents();
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'Chiaro'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const chiaro = page.url().split('/s/')[1];

    // Schede per spazio: una scheda in «Chiaro», poi uno spazio nuovo parte senza schede.
    await create(chiaro, 'Appunti');
    await page.locator('.pane.active .cs-editor').click(); await page.keyboard.type('Primo appunto.'); await sleep(800);
    // Una scheda ricordata di uno spazio che non c'è (eliminato, o di un'altra cartella).
    await page.evaluate((s) => {
      const k = `cs-layout-v3:${s}`;
      const l = JSON.parse(localStorage.getItem(k));
      l.tabs.push({ space: '01a1a879-355c-7216-bce0-a90ff4fc8cc2', id: '01a1a879-355c-7216-bce0-a90ff4fc8cc3', title: 'Fantasma' });
      localStorage.setItem(k, JSON.stringify(l));
    }, chiaro);

    // Spazio cifrato nuovo (con il portachiavi).
    await page.click('.new-space-button');
    await page.fill('#new-space-dialog input[name=name]', 'Segreto');
    await page.check('#new-space-dialog input[name=cifrato]');
    await page.click('#new-space-dialog button[type=submit]');
    await page.fill('#keyring-new-dialog input[name=password]', PASSWORD);
    await page.fill('#keyring-new-dialog input[name=password2]', PASSWORD);
    await page.click('#keyring-new-dialog button[type=submit]');
    await page.waitForSelector('#recovery-dialog[open]', { timeout: 30000 });
    await page.check('#recovery-dialog input[name=salvata]');
    await page.click('#recovery-dialog .dialog-buttons .btn-primary');
    await spaceByName('Segreto').waitFor();
    const segreto = await spaceByName('Segreto').getAttribute('data-space-node');

    // Si entra nello spazio cifrato: le schede di «Chiaro» non ci sono, e nessun errore.
    await page.goto(`http://127.0.0.1:${PORT}/s/${segreto}`);
    await space(segreto).waitFor();
    await sleep(800);
    assert.deepStrictEqual(await tabTitles(), [], 'spazio nuovo: nessuna scheda');
    await create(segreto, 'Diario di montagna');
    await page.locator('.pane.active .cs-editor').click();
    await page.keyboard.type('La cresta del Sassolungo al tramonto.'); await sleep(1500);
    await create(segreto, 'Seconda pagina');
    log('schede in «Segreto»:', (await tabTitles()).join(' | '));

    // Tornando in «Chiaro»: la sua scheda, senza quella fantasma.
    await page.goto(`http://127.0.0.1:${PORT}/s/${chiaro}`);
    await page.waitForSelector('.tab .tab-title:text("Appunti")');
    await sleep(800);
    log('schede in «Chiaro»:', (await tabTitles()).join(' | '));
    assert.deepStrictEqual(await tabTitles(), ['Appunti']);
    assert.deepStrictEqual(await errorToasts(), []);
    // E di nuovo in «Segreto»: le sue due.
    await page.goto(`http://127.0.0.1:${PORT}/s/${segreto}`);
    await page.waitForSelector('.tab .tab-title:text("Seconda pagina")');
    assert.deepStrictEqual((await tabTitles()).sort(), ['Diario di montagna', 'Seconda pagina']);
    assert.deepStrictEqual(await errorToasts(), []);

    // Tag tra alias e categorie, con il titolo «Tag».
    await page.click('.tab .tab-title:text("Diario di montagna")');
    // Il pannello può mostrare ancora «Seconda pagina»: si aspetta quello del diario.
    await page.waitForSelector('#details .details-head h2:text-is("Diario di montagna")');
    await page.waitForSelector('#details .field-tags input[name=tag]');
    const labels = await page.locator('#details section').first().locator('.field-label, label').allTextContents();
    const order = labels.map((t) => t.trim()).filter((t) => ['Alias', 'Tag', 'Categorie'].includes(t));
    log('proprietà:', order.join(' → '));
    assert.deepStrictEqual(order, ['Alias', 'Tag', 'Categorie']);
    await page.fill('#details .field-tags input[name=tag]', 'dolomiti');
    await page.press('#details .field-tags input[name=tag]', 'Enter');
    await page.waitForSelector('#details .tag-chip:has-text("#dolomiti")');
    await shot('1-tag');

    // Esporta «Diario di montagna» come pacchetto (in chiaro).
    await page.click('#details [data-action="export"]');
    await page.selectOption('#export-dialog select[name=format]', 'scrivistorie');
    assert.ok(await page.isVisible('#export-dialog .export-package-note'));
    assert.ok(!(await page.isVisible('#export-dialog .export-titles')));
    await shot('2-esporta');
    const [dl] = await Promise.all([page.waitForEvent('download'), page.click('#export-dialog button[type=submit]')]);
    const file = path.join(SP, dl.suggestedFilename());
    await dl.saveAs(file);
    log('pacchetto:', dl.suggestedFilename());
    assert.ok(dl.suggestedFilename().endsWith('.scst'), dl.suggestedFilename());
    const pkg = JSON.parse(fs.readFileSync(file, 'utf8'));
    assert.strictEqual(pkg.formato, 'scrivistorie-pacchetto');
    assert.ok(JSON.stringify(pkg.oggetti).includes('Sassolungo'));

    // Esporta tutto lo spazio cifrato dal menu ⋮: chiede conferma.
    await spaceMenu(segreto, 'Esporta lo spazio (non cifrato)…');
    await page.waitForSelector('.confirm-dialog');
    const [dl2] = await Promise.all([page.waitForEvent('download'), page.click('.confirm-dialog button[value=yes]')]);
    const whole = JSON.parse(fs.readFileSync(await dl2.path(), 'utf8'));
    log('spazio intero:', whole.oggetti.length, 'oggetti');
    assert.strictEqual(whole.oggetti.length, 2);

    // Importa il pacchetto in «Chiaro»: ora il testo c'è in chiaro, lì.
    // Il menu apre la scelta del file: la si intercetta.
    const r = space(chiaro).locator('.space-row'); await r.hover(); await r.locator('[data-row-menu]').click();
    const [chooser] = await Promise.all([page.waitForEvent('filechooser'), page.click('.row-popup button:text-is("Importa un pacchetto Scrivistorie…")')]);
    await chooser.setFiles(file);
    await page.waitForSelector('.toast:has-text("Importati 1 elemento")');
    await space(chiaro).locator('.tree .row .title:text-is("Diario di montagna")').waitFor();
    const plain = grepFiles(path.join(DATA, 'spaces', chiaro), 'Sassolungo');
    log('in chiaro in «Chiaro»:', plain.join(', '));
    assert.ok(plain.length > 0);
    assert.deepStrictEqual(grepFiles(path.join(DATA, 'spaces', segreto), 'Sassolungo'), [], 'lo spazio cifrato resta cifrato');
    await shot('3-importato');

    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    await shot('errore').catch(() => {});
    console.log('ERRORE', e.message, errs);
    process.exitCode = 1;
  } finally {
    await browser.close(); srv.kill();
  }
})();
