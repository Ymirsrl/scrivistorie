// Prova nel browser dello schema (fase 6.1): tipi del nucleo nei menu (con "Oggetto"), figlio
// proposto dal + di una riga secondo le relazioni strutturali, campo del titolo dal tipo.
// Uso: node web/e2e/schema.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'schema-data'); const PORT = 47997;
const userSpace = (data) => fs.readdirSync(path.join(data, 'spaces'))
  .find((d) => !/"kind": "trash"/.test(fs.readFileSync(path.join(data, 'spaces', d, 'space.json'), 'utf8')));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1300, height: 800 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const objects = () => {
    const dir = path.join(DATA, 'spaces', userSpace(DATA), 'objects');
    return fs.readdirSync(dir).filter((f) => f.endsWith('.json') && !f.startsWith('.')).map((f) => JSON.parse(fs.readFileSync(path.join(dir, f))));
  };
  const create = async (rowLocator, title, type) => {
    await rowLocator.hover(); await rowLocator.locator('.add-child').click();
    await page.waitForSelector('#new-object-dialog[open]');
    const proposed = await page.inputValue('#new-object-dialog select[name=type]');
    if (type) await page.selectOption('#new-object-dialog select[name=type]', type);
    await page.fill('#new-object-dialog input[name=title]', title); await page.click('#new-object-dialog button[type=submit]');
    await page.waitForSelector('#new-object-dialog[open]', { state: 'detached' }).catch(() => {});
    await sleep(400);
    return proposed;
  };
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'S'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const options = await page.$$eval('#new-object-dialog select[name=type] option', (o) => o.map((x) => x.textContent.trim()));
    log('tipi:', options.join(', '));
    assert.ok(options.includes('Oggetto') && options.includes('Personaggio') && !options.includes('Commento'));
    // Un libro al primo livello, poi un figlio: si propone Capitolo.
    assert.strictEqual(await create(page.locator('.space-row').first(), 'Il libro', 'libro'), 'appunto');
    const libro = page.locator('.row[data-open]', { hasText: 'Il libro' }).first();
    await libro.waitFor();
    assert.strictEqual(await create(libro, 'Primo'), 'capitolo');
    const capitolo = page.locator('.row[data-open]', { hasText: 'Primo' }).first();
    await capitolo.waitFor();
    assert.strictEqual(await create(capitolo, 'Arrivo'), 'scena');
    // Un oggetto: il titolo va nel campo "nome".
    await create(page.locator('.space-row').first(), 'La spada', 'oggetto');
    const all = objects();
    const by = (t) => all.find((o) => (o.fields.titolo || o.fields.nome) === t);
    assert.deepStrictEqual([by('Primo').type, by('Arrivo').type], ['capitolo', 'scena']);
    assert.strictEqual(by('La spada').fields.nome, 'La spada');
    assert.strictEqual(by('La spada').type, 'oggetto');
    // Il tipo nel pannello si chiama con il nome dello schema.
    assert.strictEqual((await page.textContent('#details .type-badge')).trim(), 'Oggetto');
    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error('ERRORE', e.message, errs); process.exitCode = 1;
    await page.screenshot({ path: path.join(SP, 'schema.png') });
  } finally { await browser.close(); srv.kill(); }
})();
