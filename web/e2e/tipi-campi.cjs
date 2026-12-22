// Prova nel browser del dialogo "Tipi e campi": tipo nuovo con campi di vari generi, campi
// aggiunti a un tipo del nucleo, opzioni, archiviazione, menu aggiornati senza ricaricare,
// campo libero adottato dal pannello dei dettagli.
// Uso: node web/e2e/tipi-campi.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'tipi-data'); const PORT = 47999;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);
const USER = path.join(DATA, 'schema', 'users', '00000000-0000-0000-0000-000000000000', 'types');
const userFiles = () => (fs.existsSync(USER) ? fs.readdirSync(USER).filter((f) => f.endsWith('.json')).map((f) => JSON.parse(fs.readFileSync(path.join(USER, f)))) : []);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1300, height: 900 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const ed = '#schema-editor';
  const addField = async (label, kind, extra = {}) => {
    await page.fill(`${ed} .schema-add-field input[name=label]`, label);
    await page.selectOption(`${ed} .schema-add-field select[name=kind]`, kind);
    if (extra.unit) await page.fill(`${ed} .schema-add-field input[name=unit]`, extra.unit);
    if (extra.decimals !== undefined) await page.fill(`${ed} .schema-add-field input[name=decimals]`, String(extra.decimals));
    if (extra.options) await page.fill(`${ed} .schema-add-field textarea[name=options]`, extra.options.join('\n'));
    await page.click(`${ed} .schema-add-field button[type=submit]`);
    await page.waitForSelector(`${ed} .schema-field .schema-field-label input[value="${label}"]`);
  };
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'S'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const space = page.url().match(/\/s\/([0-9a-f-]+)/)[1];

    // Menu Scrivistorie → Tipi e campi…
    await page.click('.menu-brand .menu-button');
    await page.click('.menu-brand [data-action="schema"]');
    await page.waitForSelector(`${ed} .schema-new-type`);
    const types = await page.$$eval(`${ed} .schema-type-link`, (l) => l.map((x) => x.textContent.trim().replace(/\s+🔒/, '')));
    log('tipi:', types.join(', '));
    assert.ok(types.includes('Oggetto') && !types.includes('Commento'));

    // Un tipo nuovo, poi i campi.
    await page.fill(`${ed} .schema-new-type input[name=label]`, 'Fazione');
    await page.fill(`${ed} .schema-new-type input[name=plural]`, 'Fazioni');
    await page.click(`${ed} .schema-new-type button[type=submit]`);
    await page.waitForSelector(`${ed} .schema-head h3:has-text("Fazione")`);
    assert.strictEqual(await page.textContent(`${ed} .schema-level`), 'tipo tuo');
    await addField('Motto', 'text');
    // Decimali e unità compaiono solo per i numeri, le opzioni solo per le scelte.
    assert.ok(await page.locator(`${ed} .schema-add-field .kind-number`).first().isHidden());
    await page.selectOption(`${ed} .schema-add-field select[name=kind]`, 'number');
    assert.ok(await page.locator(`${ed} .schema-add-field .kind-number`).first().isVisible());
    await addField('Membri', 'number', { decimals: 0, unit: 'persone' });
    await addField('Allineamento', 'select', { options: ['Buona', 'Neutrale', 'Malvagia'] });
    await addField('Fondazione', 'date');
    const fz = userFiles().find((f) => f.key === 'fazione');
    log('fazione:', fz.fields.map((f) => `${f.key}:${f.kind}`).join(', '));
    assert.deepStrictEqual(fz.fields.map((f) => f.key), ['titolo', 'motto', 'membri', 'allineamento', 'fondazione']);
    assert.strictEqual(fz.fields[0].label, 'Nome');
    assert.deepStrictEqual(fz.fields[3].options.map((o) => o.key), ['buona', 'neutrale', 'malvagia']);

    // Opzione aggiunta e archiviata; campo spostato; etichetta cambiata (la chiave resta).
    const row = page.locator(`${ed} .schema-field[data-field="allineamento"]`);
    await row.locator('input[name=add_option]').fill('Caotica');
    await row.locator('input[name=add_option]').press('Enter');
    await page.waitForSelector(`${ed} .schema-field[data-field="allineamento"] input[value="Caotica"]`);
    await page.locator(`${ed} .schema-field[data-field="allineamento"] li:has(input[value="Malvagia"]) button[name=option_deprecated]`).click();
    await page.waitForSelector(`${ed} .schema-field[data-field="allineamento"] li.deprecated`);
    await page.locator(`${ed} .schema-field[data-field="fondazione"] button[name=move][value="-1"]`).click();
    await sleep(300);
    const label = page.locator(`${ed} .schema-field[data-field="motto"] .schema-field-label input`);
    await label.fill('Grido di battaglia'); await label.press('Enter');
    await page.waitForSelector(`${ed} .schema-field[data-field="motto"] input[value="Grido di battaglia"]`);
    const fz2 = userFiles().find((f) => f.key === 'fazione');
    assert.deepStrictEqual(fz2.fields.map((f) => f.key), ['titolo', 'motto', 'membri', 'fondazione', 'allineamento']);
    assert.strictEqual(fz2.fields[1].label, 'Grido di battaglia');
    assert.ok(fz2.fields[4].options.find((o) => o.key === 'malvagia').deprecated);

    // Un campo su un tipo del nucleo: personaggio, con un file di estensione.
    await page.click(`${ed} .schema-type-link[data-type="personaggio"]`);
    await page.waitForSelector(`${ed} .schema-head h3:has-text("Personaggio")`);
    assert.strictEqual(await page.locator(`${ed} .schema-type-form`).count(), 0, 'il tipo del nucleo non si rinomina');
    await addField('Età', 'number', { decimals: 0, unit: 'anni' });
    assert.ok(userFiles().some((f) => f.extends === 'personaggio' && f.fields.some((x) => x.key === 'eta')));
    await page.click('#schema-dialog .dialog-title-row button');

    // Il menu "Nuovo elemento" ha già Fazione (senza ricaricare la pagina).
    await page.waitForFunction(() => [...document.querySelectorAll('#new-object-dialog select[name=type] option')].some((o) => o.value === 'fazione'));
    const r = page.locator('.space-row').first(); await r.hover(); await r.locator('.add-child').click();
    await page.selectOption('#new-object-dialog select[name=type]', 'fazione');
    await page.fill('#new-object-dialog input[name=title]', 'I Lupi'); await page.click('#new-object-dialog button[type=submit]');
    await page.waitForSelector('#details form[data-field="allineamento"] select');
    await page.locator('#details form[data-field="allineamento"] select').selectOption('buona');
    await page.waitForFunction(() => document.querySelector('#details form[data-field="allineamento"] select').value === 'buona');
    const opts = await page.$$eval('#details form[data-field="allineamento"] option', (o) => o.map((x) => x.textContent));
    assert.ok(!opts.includes('Malvagia'), 'l\'opzione archiviata non si propone');
    assert.strictEqual((await page.textContent('#details .type-badge')).trim(), 'Fazione');

    // Un campo libero adottato dal pannello: diventa un campo del tipo, il file non cambia.
    await page.fill('#details .field-add input[name=field]', 'stendardo');
    await page.fill('#details .field-add input[name=value]', 'Lupo grigio');
    await page.click('#details .field-add button[type=submit]');
    await page.waitForSelector('#details form.field-free[data-field="stendardo"]');
    await page.click('#details form.field-free[data-field="stendardo"] .field-adopt');
    await page.waitForSelector('#details form.field-text[data-field="stendardo"]');
    assert.strictEqual(await page.inputValue('#details form[data-field="stendardo"] input[name=value]'), 'Lupo grigio');
    assert.ok(userFiles().find((f) => f.key === 'fazione').fields.some((f) => f.key === 'stendardo'));

    // Il tipo archiviato non si propone più per elementi nuovi.
    await page.click('.menu-brand .menu-button'); await page.click('.menu-brand [data-action="schema"]');
    await page.waitForSelector(`${ed} .schema-head h3:has-text("Fazione")`);
    await page.click(`${ed} button[name=deprecated][value="1"]:has-text("Archivia il tipo")`);
    await page.waitForSelector(`${ed} .schema-type-link.deprecated`);
    await page.screenshot({ path: path.join(SP, 'tipi-campi.png') });
    await page.click('#schema-dialog .dialog-title-row button');
    await page.waitForFunction(() => ![...document.querySelectorAll('#new-object-dialog select[name=type] option')].some((o) => o.value === 'fazione'));
    log('file dello schema:', userFiles().length);
    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error('ERRORE', e.message, errs); process.exitCode = 1;
    await page.screenshot({ path: path.join(SP, 'tipi-campi.png') });
  } finally { await browser.close(); srv.kill(); }
})();
