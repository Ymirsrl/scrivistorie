// Prova nel browser del percorso dei conflitti (Playwright). Uso: node web/e2e/conflitto.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs');
const path = require('path');
const { spawn } = require('child_process');
const SP = process.argv[2], BIN = process.argv[3];
const DATA = path.join(SP, 'e2e-conflict');
const PORT = 47600 + Math.floor(Math.random() * 100);
const BASE = `http://127.0.0.1:${PORT}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);
(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 'tok'], { stdio: 'ignore' });
  await sleep(1200);
  const browser = await chromium.launch();
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 }, colorScheme: 'dark' });
  const page = await ctx.newPage();
  const errors = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  try {
    const api = async (method, url, body) => page.evaluate(async ([m, u, b]) => {
      const r = await fetch(u, { method: m, headers: { 'Content-Type': 'application/json' }, body: b ? JSON.stringify(b) : undefined });
      return { status: r.status, json: await r.json().catch(() => null) };
    }, [method, url, body]);
    await page.goto(`${BASE}/?token=tok`);
    const sp = (await api('POST', '/api/spaces', { name: 'Prova conflitti' })).json.id;
    const blockId = '01a1a240-0000-7000-8000-000000000001';
    const obj = (await api('POST', `/api/spaces/${sp}/objects`, { type: 'scena', fields: { titolo: 'Conflitto' },
      body: [{ id: blockId, type: 'paragraph', content: [{ text: 'Testo iniziale.' }] }] })).json;
    await page.goto(`${BASE}/s/${sp}`);
    await page.click('.tree .row .title:text("Conflitto")');
    const ed = page.locator('.pane.active .cs-editor');
    await ed.click();
    await page.keyboard.press('End');
    await page.keyboard.type(' Mia aggiunta.');
    // Mentre questa finestra ha modifiche non salvate, un altro client cambia lo stesso paragrafo.
    const fresh = (await api('GET', `/api/spaces/${sp}/objects/${obj.object.id}`)).json;
    const r = await api('POST', `/api/spaces/${sp}/ops`, { object: obj.object.id, ops: [{ op: 'update_block', id: blockId, base: fresh.hashes[blockId],
      block: { id: blockId, type: 'paragraph', content: [{ text: 'Testo cambiato da un altro.' }] } }] });
    log('modifica concorrente:', r.status);
    await page.waitForSelector('.pane-banner:not([hidden])', { timeout: 8000 });
    log('avviso:', (await page.textContent('.pane-banner span')).trim());
    log('stato scheda:', await page.getAttribute('.pane-status', 'data-status'));
    await sleep(1200);
    log('stato dopo il tentativo di salvataggio:', await page.getAttribute('.pane-status', 'data-status'));
    await page.screenshot({ path: path.join(SP, 'e2e', 'conflitto-scuro.png') });
    await page.click('.pane-banner [data-reload]');
    await page.waitForFunction(() => document.querySelector('.cs-editor').textContent.includes('cambiato da un altro'));
    await page.waitForSelector('.pane-banner', { state: 'hidden' });
    log('versione salvata ricaricata; testo:', (await ed.textContent()).trim());
    const file = JSON.parse(fs.readFileSync(path.join(DATA, 'spaces', sp, 'objects', `${obj.object.id}.json`), 'utf8'));
    log('file su disco:', file.body[0].content[0].text);
  } catch (e) {
    console.error('ERRORE:', e.message);
    await page.screenshot({ path: path.join(SP, 'e2e', 'errore.png') });
    process.exitCode = 1;
  } finally {
    if (errors.length) console.log('errori:', errors);
    await browser.close();
    srv.kill();
  }
})();
