// Prova nel browser della lingua degli elementi (docs/lingua.md): un libro in inglese, un
// capitolo che la eredita (l'editor ha lang="en", nei dettagli «Eredita: Inglese (da «Snow»)»);
// scelto il francese nei dettagli, l'editor passa a lang="fr"; tornando a «Eredita», di nuovo "en";
// il libro passa al tedesco da fuori (API): il capitolo aperto segue senza riaprirlo.
// Uso: node web/e2e/lingua.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'lingua-data'); const PORT = 47991;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], { stdio: 'ignore' });
  await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1300, height: 900 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const editorLang = () => page.getAttribute('.pane .ProseMirror', 'lang');
  const waitLang = async (want) => {
    for (let i = 0; i < 40; i++) {
      if ((await editorLang()) === want) return;
      await sleep(150);
    }
    throw new Error(`lang dell'editor: ${await editorLang()}, atteso ${want}`);
  };
  let libroId;
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'S'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const space = page.url().match(/\/s\/([0-9a-f-]+)/)[1];
    await page.evaluate(async (s) => {
      const post = (body) => fetch(`/api/spaces/${s}/objects`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, credentials: 'same-origin', body: JSON.stringify(body) }).then((r) => r.json());
      const libro = await post({ type: 'libro', fields: { titolo: 'Snow', lingua: 'English' } });
      await post({ type: 'capitolo', parent: libro.object.id, fields: { titolo: 'Neige' } });
      return libro.object.id;
    }, space).then((id) => (libroId = id));
    await page.reload();

    // Il capitolo eredita l'inglese.
    await page.locator('.row[data-open]', { hasText: 'Snow' }).first().click();
    await waitLang('en');
    const neige = page.locator('.row[data-open]', { hasText: 'Neige' }).first();
    if (!(await neige.isVisible().catch(() => false))) await page.locator('.row:has(.title:text-is("Snow")) button.twisty').click();
    await neige.click();
    await page.waitForSelector('#details form[data-field="lingua"]');
    await waitLang('en');
    const sel = page.locator('#details form[data-field="lingua"] select');
    const empty = (await sel.locator('option[value=""]').textContent()).trim();
    log('voce vuota:', empty);
    assert.strictEqual(empty, 'Eredita: Inglese — English (da «Snow»)');
    assert.strictEqual(await sel.inputValue(), '');

    // In francese dai dettagli.
    await sel.selectOption('fr');
    await waitLang('fr');
    await page.waitForFunction(() => document.querySelector('#details form[data-field="lingua"] select')?.value === 'fr');
    log('capitolo in francese');

    // Di nuovo ereditata.
    await page.locator('#details form[data-field="lingua"] select').selectOption('');
    await waitLang('en');
    log('di nuovo in inglese');

    // Il libro passa al tedesco da un'altra finestra: il capitolo aperto, che eredita, si aggiorna.
    await page.evaluate(async ([s, id]) => {
      await fetch(`/api/spaces/${s}/ops`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, credentials: 'same-origin', body: JSON.stringify({ object: id, ops: [{ op: 'set_field', field: 'lingua', value: 'de' }] }) });
    }, [space, libroId]);
    await waitLang('de');
    log('capitolo aperto ora in tedesco');
    await page.evaluate(async ([s, id]) => {
      await fetch(`/api/spaces/${s}/ops`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, credentials: 'same-origin', body: JSON.stringify({ object: id, ops: [{ op: 'set_field', field: 'lingua', value: 'en' }] }) });
    }, [space, libroId]);
    await waitLang('en');

    // L'interfaccia in inglese dal menu Vista: menu, barra degli strumenti e dettagli.
    await page.locator('.menu-button', { hasText: 'Vista' }).click();
    await Promise.all([page.waitForEvent('load'), page.click('[data-ui-lang="en"]')]);
    assert.strictEqual(await page.getAttribute('html', 'lang'), 'en');
    assert.strictEqual(await page.locator('.menus .menu-button').nth(1).textContent(), 'Edit');
    await page.locator('.row[data-open]', { hasText: 'Snow' }).first().click();
    await page.waitForSelector('#details form[data-field="lingua"]');
    assert.ok((await page.getAttribute('.pane .tb-button[data-cmd="bold"]', 'title')).startsWith('Bold ('));
    assert.strictEqual((await page.textContent('.pane .tb-button[data-cmd="bold"]')).trim(), 'B');
    assert.ok((await page.textContent('#details')).includes('Properties'));
    assert.strictEqual(await page.locator('#details form[data-field="lingua"] label').textContent(), 'Language');
    assert.strictEqual(await page.locator('[data-ui-lang="en"]').getAttribute('aria-checked'), 'true');
    log('interfaccia in inglese');
    // Di nuovo in italiano.
    await page.locator('.menu-button', { hasText: 'View' }).click();
    await Promise.all([page.waitForEvent('load'), page.click('[data-ui-lang="it"]')]);
    assert.strictEqual(await page.getAttribute('html', 'lang'), 'it');

    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error(e); await page.screenshot({ path: path.join(SP, 'lingua.png') }); process.exitCode = 1;
  } finally {
    await browser.close(); srv.kill();
  }
})();
