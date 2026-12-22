// Prova nel browser delle colonne laterali ridimensionabili: trascinamento, limiti, larghezze
// ricordate dopo il ricaricamento, doppio clic per tornare all'iniziale, titolo completo come
// suggerimento. Uso: node web/e2e/colonne.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'colonne-data'); const PORT = 47993;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1400, height: 800 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const width = (sel) => page.$eval(sel, (e) => Math.round(e.getBoundingClientRect().width));
  const drag = async (side, dx) => {
    const b = await page.locator(`.col-resizer-${side}`).boundingBox();
    const x = b.x + b.width / 2; const y = b.y + 200;
    await page.mouse.move(x, y); await page.mouse.down();
    await page.mouse.move(x + dx / 2, y); await page.mouse.move(x + dx, y); await page.mouse.up();
  };
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'S'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const long = 'Un titolo molto lungo che nella colonna stretta non si legge per intero';
    const r = page.locator('.space-row').first(); await r.hover(); await r.locator('.add-child').click();
    await page.fill('#new-object-dialog input[name=title]', long); await page.click('#new-object-dialog button[type=submit]');
    await page.waitForSelector('.tree .row .title');
    assert.strictEqual(await page.getAttribute('.tree .row .title', 'title'), long);

    assert.strictEqual(await width('#left'), 260); assert.strictEqual(await width('#details'), 300);
    await drag('left', 140);
    log('sinistra:', await width('#left'));
    assert.ok(Math.abs(await width('#left') - 400) <= 2);
    await drag('right', -100);
    log('destra:', await width('#details'));
    assert.ok(Math.abs(await width('#details') - 400) <= 2);
    // Il titolo ora sta per intero (o quasi): non è più tagliato a 260 px.
    const clipped = await page.$eval('.tree .row .title', (e) => e.scrollWidth > e.clientWidth);
    log('titolo tagliato:', clipped);

    // Limiti: la sinistra non scende sotto 160, la centrale resta almeno 320.
    await drag('left', -500); assert.strictEqual(await width('#left'), 160);
    await drag('left', 2000); assert.ok(await width('#editors') >= 318, `centrale ${await width('#editors')}`);
    await drag('left', -2000); await drag('left', 240);
    const kept = await width('#left');

    await page.reload(); await page.waitForSelector('.col-resizer-left');
    assert.strictEqual(await width('#left'), kept); assert.ok(Math.abs(await width('#details') - 400) <= 2);
    await page.dblclick('.col-resizer-left'); assert.strictEqual(await width('#left'), 260);

    // Colonna nascosta: niente maniglia.
    await page.evaluate(() => document.querySelector('.columns').classList.add('hide-right'));
    assert.ok(!(await page.isVisible('.col-resizer-right')));
    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error('ERRORE', e.message, errs); process.exitCode = 1;
    await page.screenshot({ path: path.join(SP, 'colonne.png') });
  } finally { await browser.close(); srv.kill(); }
})();
