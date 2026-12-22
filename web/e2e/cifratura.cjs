// Prova nel browser degli spazi cifrati (fase 10.5): portachiavi creato al primo spazio cifrato,
// chiave di recupero, niente testo in chiaro su disco, blocco (schede chiuse), apertura dal
// pannello e al caricamento della pagina, cifratura di uno spazio esistente e ritorno in chiaro.
// Uso: node web/e2e/cifratura.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'cifratura-data'); const PORT = 48031;
const SHOTS = path.join(SP, 'cifratura-shots');
const PASSWORD = 'una frase lunga per provare';
const SEGRETO = 'Ornitorinco-violetto';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

/** I file sotto `dir` che contengono `needle` (in UTF-8). */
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
  fs.rmSync(DATA, { recursive: true, force: true }); fs.mkdirSync(SHOTS, { recursive: true });
  // Il portachiavi sta nella cartella di configurazione: una tutta per la prova.
  const CONF = path.join(SP, 'cifratura-config'); fs.rmSync(CONF, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't'], { stdio: 'ignore', env: { ...process.env, XDG_CONFIG_HOME: CONF } }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1300, height: 800 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  if (process.env.DEBUG) page.on('response', async (r) => { if (r.url().includes('/api/') && r.request().method() !== 'GET' || r.status() >= 400) log('rete', r.request().method(), r.url().replace(/^.*?:\d+/, ''), r.status(), r.status() >= 400 ? await r.text().catch(() => '') : ''); });
  const shot = (n) => page.screenshot({ path: path.join(SHOTS, `${n}.png`) });
  const space = (id) => page.locator(`li.space[data-space-node="${id}"]`);
  const spaceByName = (name) => page.locator('li.space', { has: page.locator(`.space-name:text-is("${name}")`) });
  const spaceMenu = async (id, item) => {
    const r = space(id).locator('.space-row'); await r.hover(); await r.locator('[data-row-menu]').click();
    await page.click(`.row-popup button:text-is("${item}")`);
  };
  const create = async (id, title) => {
    const r = space(id).locator('.space-row'); await r.hover(); await r.locator('.add-child').click();
    await page.fill('#new-object-dialog input[name=title]', title); await page.click('#new-object-dialog button[type=submit]');
    await page.waitForSelector(`.tab.active .tab-title:text("${title}")`);
  };
  const keyringPassword = async () => {
    await page.waitForSelector('#keyring-open-dialog[open]', { timeout: 15000 });
    // Dice di chi è il portachiavi e dove sta.
    const owner = await page.textContent('#keyring-open-dialog .keyring-owner');
    assert.ok(owner.includes('Il portachiavi di questa app') && owner.includes('portachiavi.json'), owner);
    await page.fill('#keyring-open-dialog input[name=password]', PASSWORD);
    await page.click('#keyring-open-dialog button[type=submit]');
    await page.waitForSelector('#keyring-open-dialog', { state: 'detached', timeout: 30000 }).catch(() => {});
  };
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'In chiaro'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const chiaro = page.url().split('/s/')[1];

    // Nuovo spazio cifrato: il portachiavi nasce adesso.
    await page.click('.new-space-button');
    await page.fill('#new-space-dialog input[name=name]', 'Diario');
    await page.check('#new-space-dialog input[name=cifrato]');
    await page.click('#new-space-dialog button[type=submit]');
    await page.waitForSelector('#keyring-new-dialog[open]');
    // Password troppo corta: l'errore resta nel dialogo.
    await page.fill('#keyring-new-dialog input[name=password]', 'corta');
    await page.fill('#keyring-new-dialog input[name=password2]', 'corta');
    await page.click('#keyring-new-dialog button[type=submit]');
    await page.waitForSelector('#keyring-new-dialog .dialog-error:not([hidden])');
    log('errore:', await page.textContent('#keyring-new-dialog .dialog-error'));
    await page.fill('#keyring-new-dialog input[name=password]', PASSWORD);
    await page.fill('#keyring-new-dialog input[name=password2]', PASSWORD);
    await shot('1-portachiavi');
    await page.click('#keyring-new-dialog button[type=submit]');
    await page.waitForSelector('#recovery-dialog[open]', { timeout: 30000 });
    const chiave = await page.getAttribute('#recovery-dialog .recovery-key', 'data-recovery');
    log('chiave di recupero:', chiave.length, 'caratteri');
    assert.match(chiave, /^([0-9A-Z]{4}-){12}[0-9A-Z]{4}$/);
    await shot('2-chiave-di-recupero');
    // «Fatto» resta spento finché non si conferma.
    assert.ok(await page.isDisabled('#recovery-dialog .dialog-buttons .btn-primary'));
    await page.check('#recovery-dialog input[name=salvata]');
    await page.click('#recovery-dialog .dialog-buttons .btn-primary');
    await spaceByName('Diario').waitFor();
    const diario = await spaceByName('Diario').getAttribute('data-space-node');
    assert.strictEqual(await space(diario).locator('.space-row').getAttribute('data-sealed'), 'open');

    // Un documento con un testo riconoscibile.
    await create(diario, 'Pagina riservata');
    await page.locator('.pane.active .cs-editor').click();
    await page.keyboard.type(`Oggi ho visto un ${SEGRETO} nel giardino.`);
    await sleep(1500);
    // Un tag personale: anche lui non va su disco in chiaro.
    await page.waitForSelector('#details .field-tags input[name=tag]');
    await page.fill('#details .field-tags input[name=tag]', 'Fenicottero');
    await page.press('#details .field-tags input[name=tag]', 'Enter');
    await page.waitForSelector('#details .tag-chip:has-text("#Fenicottero")');
    await shot('3-spazio-aperto');

    // Su disco non c'è nulla in chiaro: testo, titolo, nome dello spazio.
    for (const needle of [SEGRETO, 'Pagina riservata', 'Diario', 'Fenicottero']) {
      const found = grepFiles(DATA, needle);
      log(`«${needle}» su disco:`, found.length ? found.join(', ') : 'nessun file');
      assert.deepStrictEqual(found, [], needle);
    }
    // Neppure le schede ricordate nel browser hanno il titolo.
    const ls = await page.evaluate(() => JSON.stringify(Object.fromEntries(Object.entries(localStorage))));
    assert.ok(!ls.includes('Pagina riservata'), 'titolo nel localStorage');

    // Blocca tutto dal menu: la scheda si chiude, lo spazio mostra il lucchetto.
    await page.click('.menu-brand .menu-button');
    await page.click('[data-action="lock-all"]');
    await page.waitForSelector('.toast:has-text("bloccato")');
    await page.waitForFunction(() => !document.querySelector('.tab-title') || ![...document.querySelectorAll('.tab-title')].some((t) => t.textContent.includes('Pagina riservata')), null, { timeout: 5000 });
    await page.waitForSelector(`li.space[data-space-node="${diario}"] .space-row[data-sealed="locked"]`);
    const lockedName = await space(diario).locator('.space-name').textContent();
    log('nome da bloccato:', lockedName.trim());
    assert.strictEqual(lockedName.trim(), 'Spazio cifrato');
    await shot('4-bloccato');

    // Clic sullo spazio bloccato: chiede la password, poi si apre.
    await space(diario).locator('.space-row').click();
    await keyringPassword();
    await page.waitForSelector(`li.space[data-space-node="${diario}"] .space-row[data-sealed="open"]`, { timeout: 30000 });
    await space(diario).locator('.tree .row .title:text-is("Pagina riservata")').waitFor();
    log('riaperto dal pannello');

    // Bloccato e ricaricato sull'indirizzo dello spazio: la pagina chiede di aprirlo.
    await spaceMenu(diario, 'Blocca lo spazio');
    await page.waitForSelector(`li.space[data-space-node="${diario}"] .space-row[data-sealed="locked"]`);
    await page.goto(`http://127.0.0.1:${PORT}/s/${diario}`);
    await keyringPassword();
    await page.waitForSelector(`li.space[data-space-node="${diario}"] .space-row[data-sealed="open"]`, { timeout: 30000 });
    await spaceByName('Diario').waitFor();
    log('riaperto al caricamento');

    // Cifrare uno spazio esistente (il portachiavi è già aperto).
    await page.goto(`http://127.0.0.1:${PORT}/s/${chiaro}`);
    await create(chiaro, 'Appunti sparsi');
    await page.locator('.pane.active .cs-editor').click();
    await page.keyboard.type('Il pappagallo indaco canta.'); await sleep(1500);
    assert.ok(grepFiles(DATA, 'pappagallo indaco').length > 0);
    await spaceMenu(chiaro, 'Cifra lo spazio…');
    await page.waitForSelector('#encrypt-dialog[open]');
    await shot('5-cifra-spazio');
    await page.click('#encrypt-dialog button[type=submit]');
    await page.waitForSelector('#keyring-open-dialog[open], #encrypt-dialog', { state: 'attached' });
    if (await page.locator('#keyring-open-dialog[open]').count()) await keyringPassword();
    await page.waitForSelector(`li.space[data-space-node="${chiaro}"] .space-row[data-sealed="open"]`, { timeout: 30000 });
    const left = grepFiles(DATA, 'pappagallo indaco');
    log('dopo la cifratura, «pappagallo indaco» su disco:', left.length ? left.join(', ') : 'nessun file');
    assert.deepStrictEqual(left, []);

    // E indietro: «Diario» torna in chiaro.
    await spaceMenu(diario, 'Togli la cifratura…');
    await page.waitForSelector('#decrypt-dialog[open]');
    await page.click('#decrypt-dialog button[type=submit]');
    await page.waitForSelector(`li.space[data-space-node="${diario}"] .space-row:not([data-sealed="open"]):not([data-sealed="locked"])`, { timeout: 30000 });
    assert.ok(grepFiles(DATA, SEGRETO).length > 0, 'in chiaro dopo «Togli la cifratura»');
    await shot('6-in-chiaro');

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
