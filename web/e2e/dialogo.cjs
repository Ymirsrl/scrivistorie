// Prova nel browser dei dialoghi con l'AI (fase 11.1), con un servizio Chat Completions finto:
// - impostazioni: si aggiunge il servizio, si prova la connessione (elenco dei modelli);
// - dal testo aperto, AI → Nuovo dialogo: la scheda si apre accanto, con il testo come contesto;
// - la risposta arriva a pezzi, poi resta; token e costo nella testata;
// - una risposta lenta si ferma con «Ferma»;
// - dopo un ricaricamento la scheda e il dialogo ci sono ancora; l'elenco dei dialoghi.
// Uso: node web/e2e/dialogo.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const http = require('http'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'dialogo-data'); const PORT = 48051; const BASE = `http://127.0.0.1:${PORT}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

// Il servizio finto: ricorda le richieste; la pausa tra le parole si cambia da qui.
const ricevute = [];
let pausa = 30;
const finto = http.createServer((req, res) => {
  let body = '';
  req.on('data', (c) => (body += c));
  req.on('end', async () => {
    if (req.url === '/v1/models') {
      res.writeHead(200, { 'content-type': 'application/json' });
      return res.end(JSON.stringify({ data: [
        { id: 'finto/piccolo', name: 'Finto: Piccolo', context_length: 32000, pricing: { prompt: '0.0000001', completion: '0.0000004' } },
        { id: 'finto/grande', name: 'Finto: Grande', context_length: 200000, pricing: { prompt: '0.000003', completion: '0.000015' } },
      ] }));
    }
    if (req.url === '/v1/models/finto/piccolo/endpoints') {
      res.writeHead(200, { 'content-type': 'application/json' });
      return res.end(JSON.stringify({ data: { endpoints: [
        { provider_name: 'Relace', tag: 'relace/fp4', quantization: 'fp4', context_length: 32000, pricing: { prompt: '0.00000008', completion: '0.0000003' } },
        { provider_name: 'DeepInfra', tag: 'deepinfra', quantization: 'bf16', pricing: { prompt: '0.0000001', completion: '0.0000004' } },
      ] } }));
    }
    if (req.method === 'GET') {
      res.writeHead(404);
      return res.end();
    }
    ricevute.push(JSON.parse(body));
    res.writeHead(200, { 'content-type': 'text/event-stream' });
    const parole = ['Anna ', 'è ', 'la ', '**protagonista**', ': ', 'entra ', 'nel ', 'rifugio ', 'e ', 'trova ', 'il ', 'fuoco ', 'spento ', '(vedi [b1]).'];
    for (const p of parole) {
      if (res.destroyed) return;
      res.write(`data: ${JSON.stringify({ choices: [{ delta: { content: p } }] })}\n\n`);
      await sleep(pausa);
    }
    res.write(`data: ${JSON.stringify({ choices: [{ delta: {}, finish_reason: 'stop' }] })}\n\n`);
    res.write(`data: ${JSON.stringify({ choices: [], usage: { prompt_tokens: 210, completion_tokens: 13, cost: 0.00042 } })}\n\n`);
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
    await api('POST', `/api/spaces/${sp}/objects`, { type: 'scena', fields: { titolo: 'Il rifugio' },
      body: [{ id: '01a1a240-0000-7000-8000-0000000000c1', type: 'paragraph', content: [{ text: 'Anna entrò nel rifugio. Il fuoco era spento.' }] }] });
    await page.goto(`${BASE}/s/${sp}`);

    // 1. Impostazioni: un servizio compatibile OpenAI, prova di connessione, motore, modello
    //    e provider predefiniti (scelti dagli elenchi del servizio).
    await page.waitForSelector('#ai-menu:not([hidden])');
    await page.click('#ai-menu .menu-button');
    await page.click('[data-action="ai-settings"]');
    await page.waitForSelector('#ai-settings .ai-add-row');
    await page.click('#ai-settings .ai-add-row button:text("Aggiungi un servizio")');
    const card = page.locator('#ai-settings .ai-providers .ai-provider').first();
    await card.locator('label:has-text("Nome") input').fill('Finto');
    await card.locator('label:has-text("Indirizzo") input').fill(URL_FINTO);
    assert.ok(await card.locator('label:has-text("Chiave") input[type=password]').isVisible(), 'la chiave si può sempre mettere');
    await card.locator('button:text("Prova la connessione")').click();
    await page.waitForSelector('#ai-settings .ai-test:has-text("2 modelli")');
    await page.selectOption('#ai-settings .ai-picker .ai-motore', 'finto');
    const opts = await page.locator('#ai-settings .ai-picker datalist option').evaluateAll((os) => os.map((o) => `${o.value} — ${o.label}`));
    log('modelli:', opts.join(' | '));
    assert.ok(opts.some((o) => o.includes('finto/piccolo') && o.includes('$0.1 / $0.4 per M')), opts.join('\n'));
    await page.fill('#ai-settings .ai-picker .ai-modello', 'finto/piccolo');
    await page.press('#ai-settings .ai-picker .ai-modello', 'Tab');
    await page.waitForSelector('#ai-settings .ai-provider-sel:not([hidden]) option[value="relace/fp4"]', { state: 'attached' });
    log('provider:', (await page.locator('#ai-settings .ai-provider-sel option').allTextContents()).join(' | '));
    await page.selectOption('#ai-settings .ai-provider-sel', 'relace/fp4');
    if (process.env.SHOT) await page.screenshot({ path: path.join(SP, 'impostazioni-shot.png') });
    await page.click('#ai-settings .dialog-buttons .btn-primary');
    await page.waitForSelector('#ai-settings', { state: 'detached' });
    const saved = (await api('GET', '/api/ai/config')).json.config;
    assert.deepEqual(saved.predefinito, { motore: 'finto', modello: 'finto/piccolo', provider: 'relace/fp4' });
    assert.equal(saved.fornitori[0].id, 'finto');
    log('servizio configurato e provato');

    // 2. Dal testo aperto, un dialogo nuovo: si apre accanto, con il testo come contesto.
    await page.click('.tree .row .title:text("Il rifugio")');
    await page.locator('.pane.active .cs-editor').waitFor();
    await page.click('#ai-menu .menu-button');
    await page.click('[data-action="ai-new"]');
    await page.waitForSelector('.tab-dialog.active .tab-title:text("Su «Il rifugio»")');
    assert.equal(await page.locator('.pane').count(), 2, 'il dialogo sta accanto al testo');
    await page.waitForSelector('.ai-chips .ai-chip:has-text("Il rifugio")');
    await page.fill('.ai-input', 'Chi è la protagonista?');
    await page.waitForSelector('.ai-stima:has-text("token")');
    await page.press('.ai-input', 'Enter');
    await page.waitForSelector('.ai-msg.ai-user:has-text("Chi è la protagonista?")');
    await page.waitForSelector('.ai-streaming', { timeout: 5000 });
    await page.waitForSelector('.ai-msg.ai-assistant:not(.ai-streaming) strong:text("protagonista")', { timeout: 8000 });
    assert.ok((await page.textContent('.ai-msg.ai-assistant')).includes('il fuoco spento (vedi [b1]).'));
    // Gli id dei blocchi: a margine del testo, nella posizione del cursore, e nella risposta
    // un pulsante che porta al blocco.
    await page.waitForSelector('.pane .cs-editor > p.cs-ai-labelled[data-ai-label="b1"]');
    await page.locator('.cs-editor p').first().click();
    await page.waitForSelector('.pane-pos:has-text("Blocco 1 di 1 · per l\'AI b1")');
    await page.click('.tab-dialog');
    await page.click('.ai-msg.ai-assistant .ai-ref[data-ref="b1"]');
    await page.waitForFunction(() => document.querySelector('.pane.active .cs-editor > p')?.getAnimations().length > 0);
    await page.waitForSelector('.pane.active .pane-pos:has-text("per l\'AI b1")');
    assert.equal(await page.locator('.pane').count(), 2, 'il testo resta accanto al dialogo');
    assert.equal(await page.locator('.tab-dialog').count(), 1);
    await page.click('.tab-dialog');
    await page.waitForSelector('.ai-costo:has-text("223 token")');
    assert.ok((await page.textContent('.ai-costo')).includes('$0.0004'));
    const r0 = ricevute[0];
    assert.equal(r0.model, 'finto/piccolo');
    assert.deepEqual(r0.provider, { only: ['relace/fp4'], allow_fallbacks: false });
    assert.equal(await page.inputValue('.ai-head .ai-provider-sel'), 'relace/fp4');
    assert.ok(r0.messages[1].content.includes('[b1] Anna entrò nel rifugio.'), r0.messages[1].content);
    if (process.env.SHOT) await page.screenshot({ path: path.join(SP, 'dialogo-shot.png') });
    log('risposta a pezzi, con il testo come contesto:', r0.messages[1].content.split('\n')[2]);

    // Nella testata si torna a «qualsiasi provider».
    await page.selectOption('.ai-head .ai-provider-sel', '');
    await page.waitForFunction(async () => true);
    // 3. Una risposta lenta si ferma.
    pausa = 400;
    await page.fill('.ai-input', 'Raccontami di più');
    await page.click('.ai-send');
    await page.waitForSelector('.ai-streaming:has-text("Anna")', { timeout: 5000 });
    await page.click('.ai-stop');
    await page.waitForSelector('.ai-note:text("Risposta fermata.")', { timeout: 8000 });
    assert.equal(ricevute[1].provider, undefined, 'senza provider scelto');
    assert.equal(await page.locator('.ai-streaming').count(), 0);
    assert.ok(await page.isVisible('.ai-send'));
    log('risposta fermata a metà');
    pausa = 30;

    // 4. Dopo un ricaricamento: la scheda, i messaggi; l'elenco dei dialoghi.
    await page.reload();
    await page.waitForSelector('.tab-dialog .tab-title:text("Su «Il rifugio»")');
    await page.click('.tab-dialog');
    await page.waitForSelector('.ai-msg.ai-user:has-text("Raccontami di più")');
    assert.equal(await page.locator('.ai-msg.ai-assistant').count(), 2);
    await page.click('#ai-menu .menu-button');
    await page.click('[data-action="ai-list"]');
    await page.waitForSelector('#ai-list-dialog .ai-list-item:has-text("Su «Il rifugio»")');
    assert.ok((await page.textContent('#ai-list-dialog .ai-list-item')).includes('4 messaggi'));
    await page.keyboard.press('Escape');
    log('dialogo ritrovato dopo il ricaricamento');

    // La scelta fatta nella testata (qualsiasi provider) è il nuovo predefinito.
    assert.deepEqual((await api('GET', '/api/ai/config')).json.config.predefinito, { motore: 'finto', modello: 'finto/piccolo' });

    // Un testo con un titolo lungo nel contesto: il titolo si accorcia, la × resta e funziona.
    const lungo = 'Capitolo primo, in cui Anna arriva al rifugio dopo una lunga salita nella neve e trova il fuoco spento';
    await api('POST', `/api/spaces/${sp}/objects`, { type: 'scena', fields: { titolo: lungo } });
    await page.evaluate(() => document.body.dispatchEvent(new Event('cs:reload-nav')));
    await page.click('.tab:not(.tab-dialog) .tab-title:text("Il rifugio")');
    await page.click(`.tree .row .title:text("${lungo}")`);
    await page.waitForSelector(`.tab.active .tab-title:text("${lungo}")`);
    await page.click('.tab-dialog');
    await page.click('.ai-chip-row button:text("Testo aperto")');
    const chip = page.locator('.ai-chips .ai-chip', { hasText: 'Capitolo primo' });
    await chip.waitFor();
    const box = await chip.boundingBox();
    assert.ok(box.width < 300, `il chip non si allarga: ${box.width}`);
    await chip.locator('.ai-chip-x').click();
    await page.waitForFunction(() => ![...document.querySelectorAll('.ai-chips .ai-chip')].some((c) => c.textContent.includes('Capitolo primo')));
    log('titolo lungo nel contesto: accorciato, si toglie con la ×');

    // 5. Il titolo si cambia dalla testata.
    await page.fill('.ai-title', 'Anna e il rifugio');
    await page.press('.ai-title', 'Enter');
    await page.waitForSelector('.tab-dialog .tab-title:text("Anna e il rifugio")');
    assert.deepEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error(e);
    await page.screenshot({ path: path.join(SP, 'dialogo.png') }).catch(() => {});
    process.exitCode = 1;
  } finally {
    await browser.close(); srv.kill(); finto.close();
  }
})();
