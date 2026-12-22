// Prova nel browser di Duplica, Copia e Incolla dal menu ⋮: un elemento con figli chiede se
// copiare tutto; la copia si incolla dentro un elemento, dopo un elemento o al primo livello
// di un altro spazio.
// Uso: node web/e2e/copia.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const { randomUUID } = require('crypto');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'copia-data'); const PORT = 48131;
const SHOTS = path.join(SP, 'copia-shots');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);
const par = (text) => ({ id: randomUUID(), type: 'paragraph', content: [{ text }] });

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  fs.mkdirSync(SHOTS, { recursive: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  try {
    const newSpace = async (name) => {
      await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
      await page.fill('#space-name', name); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
      return page.url().split('/s/')[1];
    };
    const b = await newSpace('Il bivacco');
    const a = await newSpace('Il rifugio');
    const create = (space, title, parent, body) => page.evaluate(async ([space, title, parent, body]) => {
      const r = await fetch(`/api/spaces/${space}/objects`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'capitolo', parent, fields: { titolo: title }, body }) });
      if (!r.ok) throw new Error(await r.text());
      return (await r.json()).object.id;
    }, [space, title, parent, body]);
    const titles = (space, parent) => page.evaluate(async ([space, parent]) =>
      (await (await fetch(`/api/spaces/${space}/tree${parent ? `?parent=${parent}` : ''}`)).json()).map((n) => n.title), [space, parent]);
    const cap = await create(a, 'La frana', null, [par('Il ghiaione si mosse di notte.')]);
    await create(a, 'Sotto i sassi', cap, [par('Una scena.')]);
    const dopo = await create(a, 'Dopo', null, [par('Altro.')]);
    await page.reload();
    const row = (space, title) => page.locator(`li.space[data-space-node="${space}"] .row:has(.title:text-is("${title}"))`).first();
    const menu = async (r, label) => {
      await r.hover();
      await r.locator('[data-row-menu]').click();
      await page.click(`.row-popup button:text-is(${JSON.stringify(label)})`);
    };
    await row(a, 'La frana').waitFor();

    // 1. Duplica: chiede (ci sono figli); con tutto il contenuto, subito dopo l'originale.
    await menu(row(a, 'La frana'), 'Duplica');
    await page.waitForSelector('.copy-dialog[open]');
    await page.screenshot({ path: path.join(SHOTS, '1-domanda.png') });
    await page.click('.copy-dialog button[value="all"]');
    await row(a, 'La frana (copia)').waitFor({ timeout: 10000 });
    assert.deepStrictEqual(await titles(a), ['La frana', 'La frana (copia)', 'Dopo']);
    const copia = await page.evaluate(async (a) => (await (await fetch(`/api/spaces/${a}/tree`)).json())[1].id, a);
    assert.deepStrictEqual(await titles(a, copia), ['Sotto i sassi']);
    log('duplicato con i figli, dopo l\'originale');

    // 2. Copia solo l'elemento e incolla dentro «Dopo».
    await menu(row(a, 'La frana'), 'Copia');
    await page.click('.copy-dialog button[value="one"]');
    await menu(row(a, 'Dopo'), 'Incolla «La frana» qui dentro');
    await page.waitForFunction(async ([a, dopo]) =>
      (await (await fetch(`/api/spaces/${a}/tree?parent=${dopo}`)).json()).length === 1, [a, dopo], { timeout: 10000 });
    assert.deepStrictEqual(await titles(a, dopo), ['La frana']);
    const solo = await page.evaluate(async ([a, dopo]) => (await (await fetch(`/api/spaces/${a}/tree?parent=${dopo}`)).json())[0], [a, dopo]);
    assert.strictEqual(solo.has_children ?? false, false, 'solo l\'elemento, senza figli');
    log('copiato solo l\'elemento, incollato dentro un altro');

    // 3. Gli appunti restano: incolla al primo livello di un altro spazio (menu dello spazio),
    // poi dopo un elemento.
    const spaceRow = page.locator(`li.space[data-space-node="${b}"] .space-row`);
    await spaceRow.hover();
    await spaceRow.locator('[data-row-menu]').click();
    await page.click('.row-popup button:text-is("Incolla «La frana» qui")');
    await page.waitForFunction(async (b) => (await (await fetch(`/api/spaces/${b}/tree`)).json()).length === 1, b, { timeout: 10000 });
    assert.deepStrictEqual(await titles(b), ['La frana']);
    await menu(row(a, 'La frana'), 'Incolla «La frana» dopo questo');
    await page.waitForFunction(async (a) => (await (await fetch(`/api/spaces/${a}/tree`)).json()).length === 4, a, { timeout: 10000 });
    assert.deepStrictEqual(await titles(a), ['La frana', 'La frana (copia)', 'La frana (copia)', 'Dopo']);
    await page.screenshot({ path: path.join(SHOTS, '2-incollato.png') });
    log('incollato in un altro spazio e dopo un elemento');

    // 4. Un elemento senza figli non chiede nulla.
    await menu(row(b, 'La frana'), 'Duplica');
    await page.waitForFunction(async (b) => (await (await fetch(`/api/spaces/${b}/tree`)).json()).length === 2, b, { timeout: 10000 });
    assert.deepStrictEqual(await titles(b), ['La frana', 'La frana (copia)']);
    assert.strictEqual(await page.locator('.copy-dialog[open]').count(), 0);
    log('senza figli: nessuna domanda');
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
