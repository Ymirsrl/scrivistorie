// Prova nel browser della lettura dell'AI (fase 11.2), con un servizio Chat Completions finto:
// - «L'AI può … leggere»: di partenza solo il contesto (niente strumenti di lettura al modello);
// - con «anche i collegati» il modello cerca Anna (citata nella scena) e la legge: righe
//   «ha cercato» e «ha letto «Anna»» nel filo;
// - «＋ Collegati» aggiunge al contesto i documenti collegati al testo aperto;
// - la scelta resta per i dialoghi nuovi.
// Uso: node web/e2e/lettura.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const http = require('http'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'lettura-data'); const PORT = 48054; const BASE = `http://127.0.0.1:${PORT}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

const ricevute = [];
const sse = (res, o) => res.write(`data: ${JSON.stringify(o)}\n\n`);
const finto = http.createServer((req, res) => {
  let body = '';
  req.on('data', (c) => (body += c));
  req.on('end', () => {
    if (req.method === 'GET') {
      res.writeHead(200, { 'content-type': 'application/json' });
      return res.end(JSON.stringify({ data: [{ id: 'finto/piccolo' }] }));
    }
    const b = JSON.parse(body);
    ricevute.push(b);
    res.writeHead(200, { 'content-type': 'text/event-stream' });
    const nomi = (b.tools || []).map((t) => t.function.name);
    const giri = b.messages.filter((m) => m.role === 'tool').length;
    const chiama = (name, args) => {
      sse(res, { choices: [{ delta: { tool_calls: [{ index: 0, id: `c${giri}`, type: 'function', function: { name, arguments: JSON.stringify(args) } }] } }] });
      sse(res, { choices: [{ delta: {}, finish_reason: 'tool_calls' }] });
    };
    if (nomi.includes('cerca') && giri === 0) chiama('cerca', { testo: 'Anna' });
    else if (nomi.includes('leggi') && giri === 1) chiama('leggi', { oggetto: 'o2' });
    else {
      const ultimo = b.messages[b.messages.length - 1];
      const visto = ultimo.role === 'tool' && ultimo.content.includes('Guida alpina') ? 'Ho letto la scheda di Anna.' : 'Ho letto solo la scena.';
      sse(res, { choices: [{ delta: { content: visto } }] });
      sse(res, { choices: [{ delta: {}, finish_reason: 'stop' }] });
    }
    res.end('data: [DONE]\n\n');
  });
});

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  await new Promise((r) => finto.listen(0, '127.0.0.1', r));
  const URL_FINTO = `http://127.0.0.1:${finto.address().port}/v1`;
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1400, height: 950 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  page.on('dialog', (d) => { errs.push(`dialogo del browser: ${d.message()}`); d.dismiss(); });
  const api = (method, url, body) => page.evaluate(async ([m, u, b]) => {
    const r = await fetch(u, { method: m, headers: { 'Content-Type': 'application/json' }, body: b ? JSON.stringify(b) : undefined });
    return { status: r.status, json: await r.json().catch(() => null) };
  }, [method, url, body]);
  try {
    await page.goto(`${BASE}/?token=t`);
    const sp = (await api('POST', '/api/spaces', { name: 'Romanzo' })).json.id;
    const anna = (await api('POST', `/api/spaces/${sp}/objects`, { type: 'personaggio', fields: { nome: 'Anna' },
      body: [{ id: '01a1a240-0000-7000-8000-0000000003a1', type: 'paragraph', content: [{ text: 'Guida alpina, testarda.' }] }] })).json.object.id;
    await api('POST', `/api/spaces/${sp}/objects`, { type: 'scena', fields: { titolo: 'Il rifugio' },
      body: [{ id: '01a1a240-0000-7000-8000-0000000003c1', type: 'paragraph', content: [{ ref: anna, anchor: 'Anna' }, { text: ' entrò nel rifugio.' }] }] });
    await api('PUT', '/api/ai/config', { fornitori: [{ id: 'finto', nome: 'Finto', indirizzo: URL_FINTO }], predefinito: { motore: 'finto', modello: 'finto/piccolo' } });
    await page.goto(`${BASE}/s/${sp}`);
    await page.click('.tree .row .title:text("Il rifugio")');
    await page.locator('.pane.active .cs-editor').waitFor();
    await page.click('#ai-menu .menu-button');
    await page.click('[data-action="ai-new"]');
    await page.waitForSelector('.ai-chips .ai-chip:has-text("Il rifugio")');

    // 1. Di partenza solo il contesto: nessuno strumento di lettura.
    assert.equal(await page.inputValue('.ai-azioni select[name=lettura]'), 'nessuno');
    await page.fill('.ai-input', 'Chi è Anna?');
    await page.press('.ai-input', 'Enter');
    await page.waitForSelector('.ai-msg.ai-assistant:has-text("Ho letto solo la scena.")', { timeout: 8000 });
    assert.ok(!(ricevute[0].tools || []).some((t) => t.function.name === 'leggi'));
    log('senza permesso: niente lettura');

    // 2. Con i collegati: cerca e legge Anna.
    await page.selectOption('.ai-azioni select[name=lettura]', 'collegati');
    await page.fill('.ai-input', 'E adesso?');
    await page.press('.ai-input', 'Enter');
    await page.waitForSelector('.ai-msg.ai-assistant:has-text("Ho letto la scheda di Anna.")', { timeout: 8000 });
    await page.waitForSelector('.ai-tool:has-text("ha cercato «Anna»")');
    await page.waitForSelector('.ai-tool:has-text("ha letto «Anna»")');
    const sistema = ricevute[ricevute.length - 1].messages[0].content;
    assert.ok(sistema.includes('i documenti collegati a loro'), sistema);
    if (process.env.SHOT) await page.screenshot({ path: path.join(SP, 'lettura-shot.png') });
    log('con i collegati: ha cercato e letto Anna');

    // 3. «＋ Collegati» nel contesto, e la scelta resta per un dialogo nuovo.
    await page.click('.ai-chip-row button:text("Collegati")');
    await page.waitForSelector('.ai-chips .ai-chip:has-text("collegati a Il rifugio")');
    await page.waitForSelector('.ai-stima:has-text("token")');
    await page.click('#ai-menu .menu-button');
    await page.click('[data-action="ai-new"]');
    await page.waitForFunction(() => document.querySelectorAll('.ai-dialog').length >= 1 && [...document.querySelectorAll('.ai-azioni select[name=lettura]')].some((s) => s.offsetParent && s.value === 'collegati'));
    log('«＋ Collegati» e scelta ricordata');

    assert.deepEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.log('ERRORE', e.message, errs);
    await page.screenshot({ path: path.join(SP, 'lettura-err.png') }).catch(() => {});
    process.exitCode = 1;
  } finally {
    await browser.close(); srv.kill(); finto.close();
  }
})();
