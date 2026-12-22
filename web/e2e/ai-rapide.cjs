// Prova nel browser delle azioni rapide e dei consumi (fasi 11.5 e 11.6), con un servizio
// Chat Completions finto:
// - ✨ nella barra (solo con una selezione): «Correggi» apre un dialogo «Correggi · …» e la
//   correzione diventa una proposta nel testo;
// - «Traduci» chiede la lingua nel menu stesso;
// - il risultato si sceglie nel menu (proposte, testo nuovo, documento figlio, risposta):
//   «Nuovo documento figlio» crea un figlio con la traduzione;
// - un'azione aggiunta nelle impostazioni, con «Testo nuovo» nel menu, cambia il testo;
// - `/` nel dialogo: l'elenco dei comandi; `/correggi` manda il comando;
// - «Consumi…» mostra le chiamate per spazio; «Istruzioni dello spazio…» si salvano.
// Uso: node web/e2e/ai-rapide.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const http = require('http'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'ai-rapide-data'); const PORT = 48057; const BASE = `http://127.0.0.1:${PORT}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

const ricevute = [];
const sse = (res, o) => res.write(`data: ${JSON.stringify(o)}\n\n`);
const finto = http.createServer((req, res) => {
  let body = '';
  req.on('data', (c) => (body += c));
  req.on('end', async () => {
    if (req.method === 'GET') {
      res.writeHead(200, { 'content-type': 'application/json' });
      return res.end(JSON.stringify({ data: [{ id: 'finto/piccolo' }] }));
    }
    const b = JSON.parse(body);
    ricevute.push(b);
    res.writeHead(200, { 'content-type': 'text/event-stream' });
    const ultimo = b.messages[b.messages.length - 1];
    const nomi = (b.tools || []).map((t) => t.function.name);
    if (nomi.includes('proponi_oggetto') && ultimo.role !== 'tool' && ultimo.content.includes('`proponi_oggetto`')) {
      const args = { oggetto: 'o1', tipo: 'scena', posizione: 'dentro', campi: { titolo: 'In inglese' }, testo: ['Anna entered the shelter.'] };
      sse(res, { choices: [{ delta: { tool_calls: [{ index: 0, id: 'call_0', type: 'function', function: { name: 'proponi_oggetto', arguments: JSON.stringify(args) } }] } }] });
      sse(res, { choices: [{ delta: {}, finish_reason: 'tool_calls' }] });
    } else if (nomi.includes('proponi_modifica') && ultimo.role !== 'tool') {
      const args = { oggetto: 'o1', modifiche: [{ azione: 'modifica', blocco: 'b1', testo: 'Anna entrò nel rifugio. Il fuoco era spento.' }] };
      sse(res, { choices: [{ delta: { tool_calls: [{ index: 0, id: 'call_0', type: 'function', function: { name: 'proponi_modifica', arguments: JSON.stringify(args) } }] } }] });
      sse(res, { choices: [{ delta: {}, finish_reason: 'tool_calls' }] });
    } else {
      sse(res, { choices: [{ delta: { content: 'Fatto: «entro» → «entrò».' } }] });
      sse(res, { choices: [{ delta: {}, finish_reason: 'stop' }] });
    }
    sse(res, { choices: [], usage: { prompt_tokens: 100, completion_tokens: 10, cost: 0.001 } });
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
  const testo = () => page.locator('.pane .cs-editor p').first().innerText();
  const seleziona = async () => {
    // Sul testo della prima riga (il paragrafo può andare a capo: al centro può non esserci testo).
    await page.locator('.pane .cs-editor p').first().click({ clickCount: 3, position: { x: 12, y: 8 } });
    await page.waitForFunction(() => !document.querySelector('.tb-button[data-cmd=ai]').disabled);
  };
  try {
    await page.goto(`${BASE}/?token=t`);
    const sp = (await api('POST', '/api/spaces', { name: 'Romanzo' })).json.id;
    const obj = (await api('POST', `/api/spaces/${sp}/objects`, { type: 'scena', fields: { titolo: 'Il rifugio' },
      body: [{ id: '01a1a240-0000-7000-8000-0000000000c1', type: 'paragraph', content: [{ text: 'Anna entro nel rifugio. Il fuoco era spento.' }] }] })).json.object.id;
    const put = await api('PUT', '/api/ai/config', { fornitori: [{ id: 'finto', nome: 'Finto', indirizzo: URL_FINTO }],
      predefinito: { motore: 'finto', modello: 'finto/piccolo' } });
    assert.equal(put.status, 200, JSON.stringify(put.json));
    await page.goto(`${BASE}/s/${sp}`);
    await page.click('.tree .row .title:text("Il rifugio")');
    await page.locator('.pane.active .cs-editor').waitFor();

    // 1. ✨ solo con una selezione; «Correggi» → dialogo e proposta.
    assert.ok(await page.locator('.tb-button[data-cmd=ai]').isDisabled(), '✨ senza selezione è spento');
    await seleziona();
    await page.click('.tb-button[data-cmd=ai]');
    await page.waitForSelector('.ai-quick .ai-quick-item');
    assert.deepEqual(await page.locator('.ai-quick-item').allInnerTexts(), ['Correggi', 'Riscrivi', 'Accorcia', 'Allunga', 'Continua', 'Traduci', 'Riassumi']);
    await page.click('.ai-quick-item[data-comando=correggi]');
    await page.waitForSelector('.tab:has-text("Correggi · Il rifugio")', { timeout: 8000 });
    await page.waitForSelector('.ai-card-proposte:has-text("1 proposta su «Il rifugio»")', { timeout: 8000 });
    assert.ok(ricevute[0].messages.some((m) => m.role === 'user' && m.content.includes('testo selezionato: «Anna entro nel rifugio. Il fuoco era spento.»')));
    assert.deepEqual(ricevute[0].tools.map((t) => t.function.name), ['proponi_modifica', 'proponi_campo', 'proponi_oggetto']);
    await page.waitForSelector('.pane .cs-suggestion-head:has-text("con l\'AI")');
    assert.ok((await testo()).startsWith('Anna entro'), 'il testo resta com\'era finché non si accetta');
    log('Correggi: dialogo e proposta');
    await page.click('.ai-card-proposte button:text("Rifiuta tutte")');
    await page.waitForSelector('.ai-card-proposte .ai-card-result:has-text("1 rifiutate")');

    // 2. «Traduci» chiede la lingua.
    await page.click('.tab:not(.tab-dialog):has-text("Il rifugio")');
    await seleziona();
    await page.click('.tb-button[data-cmd=ai]');
    await page.click('.ai-quick-item[data-comando=traduci]');
    await page.fill('.ai-quick-ask', 'inglese');
    await page.press('.ai-quick-ask', 'Enter');
    await page.waitForSelector('.tab:has-text("Traduci · Il rifugio")', { timeout: 8000 });
    await page.waitForFunction(() => document.querySelectorAll('.ai-card-proposte').length >= 1);
    assert.ok(ricevute.some((r) => r.messages.some((m) => m.role === 'user' && /inglese/.test(m.content))));
    log('Traduci chiede la lingua');

    // 3. Un'azione nuova con «Applica subito», dalle impostazioni.
    await page.click('#ai-menu .menu-button');
    await page.click('[data-action="ai-settings"]');
    await page.waitForSelector('.ai-command');
    assert.equal(await page.locator('.ai-command').count(), 7);
    await page.click('button:text("＋ Aggiungi un\'azione")');
    const nuova = page.locator('.ai-command').last();
    await nuova.locator('input[name=nome]').fill('Sistema accenti');
    await nuova.locator('textarea[name=istruzione]').fill('Sistema gli accenti: {selezione}');
    await nuova.locator('select[name=destinazione]').selectOption('applica');
    await page.locator('input[name=limite-spesa_giorno]').fill('5');
    await page.click('#ai-settings .dialog-buttons button:text("Salva")');
    await page.waitForSelector('#ai-settings', { state: 'detached' });
    const cfg = (await api('GET', '/api/ai/config')).json.config;
    assert.equal(cfg.comandi.length, 8);
    assert.equal(cfg.comandi[7].id, 'sistema-accenti');
    assert.equal(cfg.limiti.spesa_giorno, 5);
    await page.click('.tab:not(.tab-dialog):has-text("Il rifugio")');
    await seleziona();
    await page.click('.tb-button[data-cmd=ai]');
    assert.ok(await page.isChecked('.ai-quick input[name=ai-risultato][value=proposta]'), 'di partenza: proposte');
    await page.check('.ai-quick input[name=ai-risultato][value=applica]');
    await page.click('.ai-quick-item[data-comando=sistema-accenti]');
    await page.waitForSelector('.ai-card-applicate:has-text("1 modifica applicata a «Il rifugio»")', { timeout: 8000 });
    await page.waitForFunction(() => document.querySelector('.pane .cs-editor p')?.textContent.startsWith('Anna entrò'));
    const ob = (await api('GET', `/api/spaces/${sp}/objects/${obj}`)).json;
    assert.equal(ob.object.body[0].content[0].text, 'Anna entrò nel rifugio. Il fuoco era spento.');
    log('Applica subito: il testo è cambiato');

    // 3b. Il risultato scelto nel menu: un documento figlio (la scelta si ricorda).
    ricevute.length = 0;
    await page.click('.tab:not(.tab-dialog):has-text("Il rifugio")');
    await seleziona();
    await page.click('.tb-button[data-cmd=ai]');
    assert.ok(await page.isChecked('.ai-quick input[name=ai-risultato][value=applica]'), 'la scelta si ricorda');
    await page.check('.ai-quick input[name=ai-risultato][value=figlio]');
    await page.click('.ai-quick-item[data-comando=traduci]');
    await page.fill('.ai-quick-ask', 'inglese');
    await page.press('.ai-quick-ask', 'Enter');
    await page.waitForSelector('.ai-card-creati:has-text("1 documento nuovo dentro «Il rifugio»")', { timeout: 8000 });
    assert.ok(ricevute[0].messages.some((m) => m.role === 'user' && m.content.includes('`proponi_oggetto`')));
    const figli = (await api('GET', `/api/spaces/${sp}/tree?parent=${obj}`)).json;
    assert.equal(figli[0].title, 'In inglese');
    await page.click('.ai-card-creati button:text("Apri")');
    await page.waitForSelector('.tab:has-text("In inglese")');
    await page.click('.tab:not(.tab-dialog):has-text("Il rifugio")');
    await seleziona();
    await page.click('.tb-button[data-cmd=ai]');
    assert.ok(await page.isChecked('.ai-quick input[name=ai-risultato][value=figlio]'), 'la scelta si ricorda');
    await page.check('.ai-quick input[name=ai-risultato][value=proposta]');
    await page.keyboard.press('Escape');
    log('documento figlio dal menu ✨');

    // 4. `/` nel dialogo.
    await page.fill('.ai-input', '/co');
    await page.waitForSelector('.ai-cmd-hint:not([hidden]) .ai-cmd-item:has-text("/correggi")');
    assert.ok(await page.locator('.ai-cmd-item:has-text("/continua")').count());
    await page.press('.ai-input', 'Tab');
    assert.equal(await page.inputValue('.ai-input'), '/correggi ');
    const prima = ricevute.length;
    await page.press('.ai-input', 'Enter');
    await page.waitForFunction((n) => document.querySelectorAll('.ai-msg.ai-assistant').length >= 2, null, { timeout: 8000 });
    await sleep(300);
    const r = ricevute[prima];
    assert.ok(r.messages.some((m) => m.role === 'user' && m.content.startsWith('Correggi ortografia')), 'il comando diventa il messaggio');
    log('/correggi nel dialogo');

    // 5. Consumi e istruzioni dello spazio.
    await page.click('#ai-menu .menu-button');
    await page.click('[data-action="ai-consumi"]');
    await page.waitForSelector('#ai-consumi .ai-consumi-table td:text("Romanzo")');
    assert.ok(await page.locator('#ai-consumi:has-text("al giorno 5")').count());
    await page.click('#ai-consumi .icon-btn');
    await page.click('#ai-menu .menu-button');
    await page.click('[data-action="ai-istruzioni"]');
    await page.fill('#ai-istruzioni textarea', 'Terza persona, passato remoto.');
    await page.click('#ai-istruzioni button:text("Salva")');
    await page.waitForSelector('#ai-istruzioni', { state: 'detached' });
    assert.equal((await api('GET', `/api/spaces/${sp}/ai`)).json.istruzioni, 'Terza persona, passato remoto.');
    log('consumi e istruzioni dello spazio');

    assert.deepEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.log('ERRORE', e.message, errs);
    await page.screenshot({ path: path.join(SP, 'ai-rapide-err.png') }).catch(() => {});
    process.exitCode = 1;
  } finally {
    await browser.close(); srv.kill(); finto.close();
  }
})();
