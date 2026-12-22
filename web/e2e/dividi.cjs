// Prova nel browser di «Dividi…» (6 dicembre 2026): un documento con due titoli di livello 2
// si divide dal menu ⋮; i due figli compaiono nell'albero, e nel documento il testo copiato è
// proposto per l'eliminazione, un capitolo per volta.
// Uso: node web/e2e/dividi.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const { randomUUID } = require('crypto');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'dividi-data'); const PORT = 48141;
const SHOTS = path.join(SP, 'dividi-shots');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);
const par = (text) => ({ id: randomUUID(), type: 'paragraph', content: [{ text }] });
const tit = (text) => ({ id: randomUUID(), type: 'heading', level: 2, content: [{ text }] });

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  fs.mkdirSync(SHOTS, { recursive: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'Romanzo'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const sp = page.url().split('/s/')[1];
    const body = [par('Introduzione.'), tit('Il rifugio'), par('La stufa era accesa.'), tit('La valanga'), par('Venne giù di notte.')];
    const doc = await page.evaluate(async ([sp, body]) => {
      const r = await fetch(`/api/spaces/${sp}/objects`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'libro', fields: { titolo: 'Il libro' }, body }) });
      if (!r.ok) throw new Error(await r.text());
      return (await r.json()).object.id;
    }, [sp, body]);
    await page.reload();
    const row = (title) => page.locator(`li.space[data-space-node="${sp}"] .row:has(.title:text-is("${title}"))`).first();
    await row('Il libro').waitFor();

    // 1. Menu ⋮ → Dividi…: il dialogo propone «Titolo 2 (2)» con i due capitoli in anteprima.
    await row('Il libro').hover();
    await row('Il libro').locator('[data-row-menu]').click();
    await page.click('.row-popup button:text-is("Dividi…")');
    await page.waitForSelector('.split-dialog[open]');
    await page.waitForSelector('.split-dialog .split-preview li:has-text("La valanga")');
    assert.ok(await page.locator('.split-dialog label:has-text("Titolo 2 (2)") input:checked').count(), 'Titolo 2 scelto');
    await page.screenshot({ path: path.join(SHOTS, '1-dialogo.png') });
    log('dialogo con l\'anteprima');

    // 2. Dividi: due figli sotto il libro.
    await page.click('.split-dialog button.btn-primary');
    await page.waitForFunction(async ([sp, doc]) =>
      (await (await fetch(`/api/spaces/${sp}/tree?parent=${doc}`)).json()).length === 2, [sp, doc], { timeout: 10000 });
    const kids = await page.evaluate(async ([sp, doc]) => (await (await fetch(`/api/spaces/${sp}/tree?parent=${doc}`)).json()).map((n) => n.title), [sp, doc]);
    assert.deepStrictEqual(kids, ['Il rifugio', 'La valanga']);
    await row('Il rifugio').waitFor();
    log('due figli nell\'albero');

    // 3. Nel libro: il primo capitolo proposto per l'eliminazione, copiato in «Il rifugio».
    await row('Il libro').click();
    const box = page.locator('.pane.active .cs-suggestion', { hasText: 'Il rifugio' });
    await box.waitFor({ timeout: 10000 });
    assert.strictEqual(await page.locator('.pane.active .cs-suggested-delete').count(), 4, 'quattro blocchi evidenziati');
    await page.screenshot({ path: path.join(SHOTS, '2-proposte.png') });
    await box.locator('[data-suggestion-action="accept"]').click();
    await page.waitForFunction(() => !document.querySelector('.pane.active .ProseMirror')?.textContent.includes('La stufa'), null, { timeout: 10000 });
    const text = await page.locator('.pane.active .ProseMirror').textContent();
    assert.ok(text.includes('Introduzione.') && text.includes('Venne giù di notte.'), text);
    assert.strictEqual(await page.locator('.pane.active .cs-suggestion').count(), 1, 'resta la proposta del secondo capitolo');
    log('accettato il primo capitolo: il testo resta per il secondo');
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
