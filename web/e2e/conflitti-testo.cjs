// Prova nel browser dei conflitti di sincronizzazione nel testo (conflitti.js): i due paragrafi
// intorno alla nota «⚠ Conflitto…» hanno i loro colori; i pulsanti sulla nota risolvono e i
// paragrafi tornano normali. Anche una nota cancellata a mano toglie i colori.
// Uso: node web/e2e/conflitti-testo.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const { randomUUID } = require('crypto');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'conflitti-data'); const PORT = 48141;
const SHOTS = path.join(SP, 'conflitti-shots');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);
const par = (text) => ({ id: randomUUID(), type: 'paragraph', content: [{ text }] });
// La nota com'è scritta dall'unione (in italiano, e in inglese per il secondo conflitto).
const mark = (lang) => fs.readFileSync(path.join(__dirname, `../../locales/${lang}/interfaccia.ftl`), 'utf8')
  .match(/^sync-conflict-mark = (.*)$/m)[1];

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  fs.mkdirSync(SHOTS, { recursive: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'Conflitti'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const space = page.url().split('/s/')[1];
    const body = [
      par('Inizio.'),
      par('La versione di qui.'), par(mark('it')), par('La versione di là.'),
      par('In mezzo.'),
      par('Mia seconda.'), par(mark('en')), par('Loro seconda.'),
      par('Fine.'),
    ];
    const id = await page.evaluate(async ([space, body]) => {
      const r = await fetch(`/api/spaces/${space}/objects`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'capitolo', fields: { titolo: 'Il rifugio' }, body }) });
      return (await r.json()).object.id;
    }, [space, body]);
    await page.reload();
    await page.click(`.row[data-open="${id}"]`);
    const ed = '.pane.active .cs-editor';
    await page.waitForSelector(`${ed}:has-text("La versione di qui")`);
    assert.strictEqual(await page.locator(`${ed} .cs-conflict-local`).count(), 2);
    assert.strictEqual(await page.locator(`${ed} .cs-conflict-remote`).count(), 2);
    assert.strictEqual(await page.locator(`${ed} .cs-conflict-local`).first().innerText(), 'La versione di qui.');
    assert.strictEqual(await page.locator(`${ed} .cs-conflict-remote`).first().innerText(), 'La versione di là.');
    const bg = await page.locator(`${ed} .cs-conflict-local`).first().evaluate((e) => getComputedStyle(e).backgroundColor);
    const bg2 = await page.locator(`${ed} .cs-conflict-remote`).first().evaluate((e) => getComputedStyle(e).backgroundColor);
    assert.notStrictEqual(bg, bg2, 'due sfondi diversi');
    await page.screenshot({ path: path.join(SHOTS, '1-conflitti.png') });
    log('colori sui paragrafi in conflitto (nota in italiano e in inglese)');

    // Il primo: si tiene la versione arrivata.
    await page.locator(`${ed} .cs-conflict-actions`).first().locator('[data-conflict-keep="remote"]').click();
    await page.waitForFunction((ed) => document.querySelectorAll(`${ed} .cs-conflict-local`).length === 1, ed);
    const texts = () => page.locator(`${ed} > *`).allInnerTexts();
    let t = await texts();
    assert.ok(!t.some((x) => x.includes('La versione di qui')), 'la versione di qui è tolta');
    assert.ok(t.some((x) => x === 'La versione di là.'));
    assert.strictEqual(await page.locator(`${ed} p:text-is("La versione di là.")`).getAttribute('class'), null, 'il paragrafo è tornato normale');
    log('tenuta la versione arrivata: paragrafo normale');

    // Il secondo: la nota cancellata a mano (tutte e due le versioni restano, senza colori).
    const note = page.locator(`${ed} p.cs-conflict-note`);
    await note.click({ position: { x: 5, y: 5 }, clickCount: 3 });
    await page.keyboard.press('Backspace');
    await page.keyboard.press('Backspace');
    await page.waitForFunction((ed) => !document.querySelector(`${ed} .cs-conflict, ${ed} .cs-conflict-note`), ed);
    t = await texts();
    assert.ok(t.includes('Mia seconda.') && t.includes('Loro seconda.'));
    await page.screenshot({ path: path.join(SHOTS, '2-risolti.png') });
    log('nota cancellata a mano: colori tolti');

    // Salvato: niente più note nel documento.
    await page.waitForFunction(async ([space, id]) => {
      const o = (await (await fetch(`/api/spaces/${space}/objects/${id}`)).json()).object;
      return o.body.length === 6 && !o.body.some((b) => JSON.stringify(b).includes('⚠'));
    }, [space, id], { timeout: 10000 });
    log('salvato senza note');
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
