// Prova nel browser delle cartelle editoriali: nei conteggi del testo, 1800 caratteri a
// cartella; Vista → Caratteri per cartella… cambia il valore, che resta dopo un ricaricamento.
// Uso: node web/e2e/cartelle.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'cartelle-data'); const PORT = 48053; const BASE = `http://127.0.0.1:${PORT}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1300, height: 900 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const api = (method, url, body) => page.evaluate(async ([m, u, b]) => {
    const r = await fetch(u, { method: m, headers: { 'Content-Type': 'application/json' }, body: b ? JSON.stringify(b) : undefined });
    return { status: r.status, json: await r.json().catch(() => null) };
  }, [method, url, body]);
  const stat = () => page.textContent('#details [data-stat="cartelle"]');
  try {
    await page.goto(`${BASE}/?token=t`);
    const sp = (await api('POST', '/api/spaces', { name: 'Romanzo' })).json.id;
    // 3600 caratteri, spazi inclusi: 400 volte "Anna sale" (9 caratteri).
    const testo = 'Anna sale'.repeat(400);
    const r = await api('POST', `/api/spaces/${sp}/objects`, { type: 'scena', fields: { titolo: 'Salita' }, body: [{ id: '01a1a240-0000-7000-8000-0000000000d1', type: 'paragraph', content: [{ text: testo }] }] });
    if (r.status >= 300) throw new Error(JSON.stringify(r.json));
    await page.goto(`${BASE}/s/${sp}`);
    await page.click('.tree .row .title:text("Salita")');
    await page.waitForSelector('#details [data-stat="cartelle"]');
    await page.waitForFunction(() => document.querySelector('#details [data-stat="cartelle"]').textContent === '2,0');
    assert.equal(await page.textContent('#details [data-stat="cartelle"]').then(() => page.textContent('#details dt:has(+ [data-stat="cartelle"])')), 'Cartelle (1800 caratteri)');
    log('3600 caratteri:', await stat(), 'cartelle da 1800');

    await page.click('.menu-button:text("Vista")');
    await page.click('[data-action="cartella"]');
    await page.fill('#cartella-dialog input[name=caratteri]', '1500');
    await page.click('#cartella-dialog button[type=submit]');
    await page.waitForFunction(() => document.querySelector('#details [data-stat="cartelle"]').textContent === '2,4');
    log('con 1500 caratteri:', await stat());

    await page.reload();
    await page.click('.tree .row .title:text("Salita")');
    await page.waitForFunction(() => document.querySelector('#details [data-stat="cartelle"]')?.textContent === '2,4');
    log('dopo il ricaricamento resta 1500');

    await page.click('.menu-button:text("Vista")');
    await page.click('[data-action="cartella"]');
    await page.click('#cartella-dialog button:text("Torna a 1800")');
    await page.click('#cartella-dialog button[type=submit]');
    await page.waitForFunction(() => document.querySelector('#details [data-stat="cartelle"]').textContent === '2,0');
    assert.deepEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error(e);
    await page.screenshot({ path: path.join(SP, 'cartelle.png') }).catch(() => {});
    process.exitCode = 1;
  } finally {
    await browser.close(); srv.kill();
  }
})();
