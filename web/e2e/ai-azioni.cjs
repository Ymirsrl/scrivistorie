// Prova nel browser dei commenti e delle proposte scritti dall'AI (fase 11.3), con un servizio
// Chat Completions finto che chiama gli strumenti che riceve:
// - nella finestra del dialogo «L'AI può: commentare / proporre modifiche», scelto di volta in volta;
// - solo commenti: al modello arriva solo `commenta`; il commento compare nel testo, con il modello;
//   nel dialogo una scheda «1 commento su «Il rifugio»»;
// - con le modifiche: la proposta compare nel testo «con l'AI»; dalla scheda «Accetta tutte»
//   il testo cambia;
// - dopo un ricaricamento le scelte e le schede restano.
// Uso: node web/e2e/ai-azioni.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const http = require('http'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'ai-azioni-data'); const PORT = 48052; const BASE = `http://127.0.0.1:${PORT}`;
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
    if (nomi.length && ultimo.role !== 'tool') {
      const chiamate = [];
      if (nomi.includes('commenta')) {
        chiamate.push({ name: 'commenta', arguments: { blocco: 'b1', testo: 'Il fuoco spento è un buon segnale: sviluppalo.', citazione: 'Il fuoco era spento.' } });
      }
      if (nomi.includes('proponi_modifica')) {
        chiamate.push({ name: 'proponi_modifica', arguments: { oggetto: 'o1', modifiche: [{ azione: 'modifica', blocco: 'b1', testo: 'Anna entrò nel rifugio. Il fuoco era spento da ore.' }] } });
      }
      chiamate.forEach((c, i) => sse(res, { choices: [{ delta: { tool_calls: [{ index: i, id: `call_${i}`, type: 'function', function: { name: c.name, arguments: JSON.stringify(c.arguments) } }] } }] }));
      sse(res, { choices: [{ delta: {}, finish_reason: 'tool_calls' }] });
    } else {
      sse(res, { choices: [{ delta: { content: nomi.length ? 'Ho segnalato il punto su [b1].' : 'Risposta senza strumenti.' } }] });
      sse(res, { choices: [{ delta: {}, finish_reason: 'stop' }] });
    }
    sse(res, { choices: [], usage: { prompt_tokens: 100, completion_tokens: 10 } });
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
    const obj = (await api('POST', `/api/spaces/${sp}/objects`, { type: 'scena', fields: { titolo: 'Il rifugio' },
      body: [{ id: '01a1a240-0000-7000-8000-0000000000c1', type: 'paragraph', content: [{ text: 'Anna entrò nel rifugio. Il fuoco era spento.' }] }] })).json.object.id;
    const put = await api('PUT', '/api/ai/config', { fornitori: [{ id: 'finto', nome: 'Finto', indirizzo: URL_FINTO }],
      predefinito: { motore: 'finto', modello: 'finto/piccolo' } });
    assert.equal(put.status, 200, JSON.stringify(put.json));
    await page.goto(`${BASE}/s/${sp}`);
    await page.click('.tree .row .title:text("Il rifugio")');
    await page.locator('.pane.active .cs-editor').waitFor();
    await page.click('#ai-menu .menu-button');
    await page.click('[data-action="ai-new"]');
    await page.waitForSelector('.ai-chips .ai-chip:has-text("Il rifugio")');

    // 1. Di partenza l'AI può commentare, non proporre modifiche.
    assert.ok(await page.isChecked('.ai-azioni input[name=commenti]'));
    assert.ok(!(await page.isChecked('.ai-azioni input[name=modifiche]')));
    await page.fill('.ai-input', 'Che ne pensi?');
    await page.press('.ai-input', 'Enter');
    await page.waitForSelector('.ai-card-commenti:has-text("1 commento su «Il rifugio»")', { timeout: 8000 });
    await page.waitForSelector('.ai-msg.ai-assistant:has-text("Ho segnalato il punto")');
    assert.deepEqual(ricevute[0].tools.map((t) => t.function.name), ['commenta']);
    assert.ok(ricevute[0].messages[0].content.includes('Non hai il permesso di proporre modifiche'));
    assert.equal(await page.locator('.ai-tool:has-text("commenta")').count(), 0, 'la riga dello strumento lascia il posto alla scheda');
    const cs = (await api('GET', `/api/spaces/${sp}/objects/${obj}/comments`)).json;
    const lista = Array.isArray(cs) ? cs : cs.comments || cs.commenti;
    assert.equal(lista.length, 1);
    assert.equal(lista[0].via_ai, 'finto/piccolo (Finto)');
    assert.ok(lista[0].dialogo_ai);
    log('commento dall\'AI:', lista[0].via_ai);
    // Il blocco della scheda porta al testo.
    await page.click('.ai-card-commenti .ai-ref[data-ref="b1"]');
    await page.waitForSelector('.pane.active .pane-pos:has-text("per l\'AI b1")');

    // 2. Con le modifiche: la proposta compare nel testo «con l'AI»; «Accetta tutte» la applica.
    await page.click('.tab-dialog');
    await page.check('.ai-azioni input[name=modifiche]');
    await page.fill('.ai-input', 'Riscrivi l\'ultima frase');
    await page.press('.ai-input', 'Enter');
    await page.waitForSelector('.ai-card-proposte:has-text("1 proposta su «Il rifugio»")', { timeout: 8000 });
    assert.deepEqual(ricevute[2].tools.map((t) => t.function.name), ['commenta', 'proponi_modifica', 'proponi_campo', 'proponi_oggetto']);
    await page.waitForSelector('.pane .cs-suggestion-head:has-text("con l\'AI (finto/piccolo (Finto)),")');
    if (process.env.SHOT) await page.screenshot({ path: path.join(SP, 'ai-azioni-shot.png') });
    await page.click('.ai-card-proposte button:text("Accetta tutte")');
    await page.waitForSelector('.ai-card-proposte .ai-card-result:has-text("1 accettate")');
    await page.waitForSelector('.pane .cs-editor p:has-text("spento da ore.")');
    await page.waitForFunction(() => !document.querySelector('.pane .cs-suggestion'));
    log('proposta dall\'AI accettata dal dialogo');

    // 3. Dopo un ricaricamento restano le scelte e le schede.
    await page.reload();
    await page.click('.tab-dialog');
    await page.waitForSelector('.ai-card-proposte');
    assert.ok(await page.isChecked('.ai-azioni input[name=modifiche]'), 'la scelta resta per il dialogo');
    assert.equal(await page.locator('.ai-card').count(), 3);
    log('scelte e schede dopo il ricaricamento');

    assert.deepEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.log('ERRORE', e.message, errs);
    await page.screenshot({ path: path.join(SP, 'ai-azioni-err.png') }).catch(() => {});
    process.exitCode = 1;
  } finally {
    await browser.close(); srv.kill(); finto.close();
  }
})();
