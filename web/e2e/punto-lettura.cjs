// Prova nel browser del punto di lettura: si scorre un testo lungo e si mette il cursore a
// metà; chiudendo l'app (il programma si ferma e riparte) e riaprendo il documento si torna
// allo stesso paragrafo, con il cursore lì. Se il testo sopra cambia, si torna comunque allo
// stesso paragrafo. Un collegamento a un blocco preciso vince sul punto salvato.
// Uso: node web/e2e/punto-lettura.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const { randomUUID } = require('crypto');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'punto-lettura-data'); const PORT = 48161;
const SHOTS = path.join(SP, 'punto-lettura-shots');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);
const start = () => spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], { stdio: 'ignore' });

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  fs.mkdirSync(SHOTS, { recursive: true });
  let srv = start(); await sleep(1000);
  const browser = await chromium.launch();
  const ctx = await browser.newContext({ viewport: { width: 1300, height: 800 } });
  let page = await ctx.newPage();
  const errs = []; const watch = (p) => p.on('pageerror', (e) => errs.push(e.message));
  watch(page);
  const paras = Array.from({ length: 80 }, (_, i) => ({ id: randomUUID(), type: 'paragraph', content: [{ text: `Paragrafo ${i + 1}. ${'La neve cadeva sul rifugio e nessuno parlava. '.repeat(4)}` }] }));
  // Il paragrafo in cima al pannello, e quello del cursore.
  const where = (p) => p.evaluate(() => {
    const body = document.querySelector('.pane.active .pane-body');
    const top = body.getBoundingClientRect().top;
    const first = [...document.querySelectorAll('.pane.active .cs-editor p')].find((e) => e.getBoundingClientRect().bottom > top + 2);
    const sel = getSelection().anchorNode;
    const caret = sel && (sel.nodeType === 1 ? sel : sel.parentElement).closest('p');
    return { top: first && first.textContent.split('.')[0], caret: caret && caret.textContent.split('.')[0], scroll: body.scrollTop };
  });
  const open = async (p, title) => {
    await p.locator(`.row:has(.title:text-is("${title}"))`).click();
    await p.waitForSelector('.pane.active .cs-editor:has-text("Paragrafo 80")');
    await sleep(900);
  };
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'Racconti'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const space = page.url().split('/s/')[1];
    const { id } = await page.evaluate(async ([space, body]) => {
      const r = await fetch(`/api/spaces/${space}/objects`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'capitolo', fields: { titolo: 'La notte lunga' }, body }) });
      return (await r.json()).object;
    }, [space, paras]);
    await page.evaluate(async (space) => {
      await fetch(`/api/spaces/${space}/objects`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'appunto', fields: { titolo: 'Altro' }, body: [] }) });
    }, space);
    await page.reload();
    await open(page, 'La notte lunga');
    assert.strictEqual((await where(page)).top, 'Paragrafo 1');

    // 1. Si legge fino al paragrafo 47 (con la rotella) e si clicca nel 48.
    const body = page.locator('.pane.active .pane-body');
    const box = await body.boundingBox();
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    for (let i = 0; i < 60 && (await where(page)).top !== 'Paragrafo 47'; i++) {
      const w = await where(page);
      const n = parseInt(w.top.split(' ')[1], 10);
      await page.mouse.wheel(0, n < 40 ? 400 : 40);
      await sleep(60);
    }
    await page.locator('.pane.active .cs-editor p', { hasText: 'Paragrafo 48.' }).click({ position: { x: 30, y: 8 } });
    await sleep(800);
    const before = await where(page);
    log('prima:', before);
    assert.deepStrictEqual([before.top, before.caret], ['Paragrafo 47', 'Paragrafo 48']);
    await page.screenshot({ path: path.join(SHOTS, '1-letto.png') });

    // 2. L'app si chiude e riparte; nel browser, una pagina nuova.
    await page.close();
    srv.kill(); await sleep(500);
    srv = start(); await sleep(1000);
    page = await ctx.newPage(); watch(page);
    await page.goto(`http://127.0.0.1:${PORT}/s/${space}`);
    await page.waitForSelector('.pane.active .cs-editor:has-text("Paragrafo 80")');
    await sleep(900);
    let after = await where(page);
    log('dopo il riavvio:', after);
    assert.deepStrictEqual([after.top, after.caret], ['Paragrafo 47', 'Paragrafo 48']);
    assert.ok(Math.abs(after.scroll - before.scroll) < 30, `${after.scroll} ≈ ${before.scroll}`);
    // Si scrive dove era il cursore.
    await page.keyboard.press('End');
    await page.keyboard.type(' Ripreso.');
    await page.waitForSelector('.pane.active .cs-editor p:has-text("Ripreso.")');
    assert.ok((await page.textContent('.pane.active .cs-editor p:has-text("Ripreso.")')).startsWith('Paragrafo 48.'));
    await page.screenshot({ path: path.join(SHOTS, '2-riaperto.png') });
    log('dopo il riavvio: stesso paragrafo, cursore nello stesso punto');

    // 3. Il testo sopra cambia (dieci paragrafi in meno, da un'altra parte): si torna al 47.
    await sleep(1500);
    await page.evaluate(async ([space, id, ids]) => {
      const o = await (await fetch(`/api/spaces/${space}/objects/${id}`)).json();
      const hashes = o.hashes || o.object?.hashes || {};
      const ops = ids.map((b) => ({ op: 'delete_block', id: b, base: hashes[b] }));
      const r = await fetch(`/api/spaces/${space}/ops`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ object: id, ops }) });
      if (!r.ok) throw new Error(await r.text());
    }, [space, id, paras.slice(0, 10).map((p) => p.id)]);
    // Un'altra scheda, poi di nuovo questa.
    await page.locator('.row:has(.title:text-is("Altro"))').click();
    await page.waitForSelector('.tab.active .tab-title:text("Altro")');
    await page.locator('.tab .tab-title:text("La notte lunga")').click();
    await page.waitForSelector('.pane.active .cs-editor:has-text("Paragrafo 80")');
    await sleep(900);
    after = await where(page);
    log('dopo che il testo sopra è cambiato:', after);
    assert.strictEqual(after.top, 'Paragrafo 47');
    assert.ok(!(await page.textContent('.pane.active .cs-editor')).includes('Paragrafo 3.'));

    // 4. Un riferimento a un blocco preciso vince sul punto salvato.
    await page.evaluate(async ([space, block]) => {
      const list = await (await fetch(`/api/spaces/${space}/tree`)).json().catch(() => null);
      void list;
      await fetch(`/api/spaces/${space}/objects`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'appunto', fields: { titolo: 'Rimando' },
        body: [{ id: crypto.randomUUID(), type: 'paragraph', content: [{ text: 'Vedi ' }, { ref: block, anchor: 'il paragrafo tredici' }] }] }) });
    }, [space, paras[12].id]);
    await page.reload();
    await page.locator('.row:has(.title:text-is("Rimando"))').click();
    await page.locator('.pane.active .cs-ref', { hasText: 'il paragrafo tredici' }).click();
    await page.waitForSelector('.tab.active .tab-title:text("La notte lunga")');
    await sleep(1500);
    after = await where(page);
    log('dal riferimento al paragrafo 13:', after);
    assert.strictEqual(after.caret, 'Paragrafo 13');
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
