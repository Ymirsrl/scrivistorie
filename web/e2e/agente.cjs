// Prova nel browser degli agenti CLI (fase 11.4) e delle proposte di campo (11.3), con
// l'agente ACP finto di cs-ai (target/debug/cs-ai-agente-finto):
// - impostazioni: gli agenti conosciuti (non trovati), un agente aggiunto a mano;
// - dialogo con l'agente: nella testata niente modello; risposta con commento e proposta fatti
//   via MCP, il permesso per il terminale negato (riga ⚠);
// - nel testo, la proposta dell'AI ha «Apri il dialogo» e «Chiedi di rifarla» (campo del
//   messaggio preparato, modifiche permesse);
// - nei dettagli, una proposta di campo: «cambiare il campo «Titolo»», accettata dopo che il
//   campo è cambiato con «Accetta comunque».
// Uso: node web/e2e/agente.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'agente-data'); const PORT = 48053; const BASE = `http://127.0.0.1:${PORT}`;
const FINTO = path.resolve(path.dirname(BIN), 'cs-ai-agente-finto');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  if (!fs.existsSync(FINTO)) {
    console.log('SALTATA: manca', FINTO, '(cargo build --workspace)');
    return;
  }
  fs.rmSync(DATA, { recursive: true, force: true });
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
    await page.goto(`${BASE}/s/${sp}`);

    // 1. Impostazioni: gli agenti conosciuti e uno aggiunto a mano.
    await page.waitForSelector('#ai-menu:not([hidden])');
    await page.click('#ai-menu .menu-button');
    await page.click('[data-action="ai-settings"]');
    await page.waitForSelector('#ai-settings .ai-agents fieldset[data-agente="claude-code"]:has-text("claude-agent-acp")');
    assert.ok(await page.locator('#ai-settings fieldset[data-agente="codex"]').isVisible());
    await page.click('#ai-settings button:text("Aggiungi un altro agente")');
    const card = page.locator('#ai-settings .ai-agents fieldset[data-agente="agente"]');
    await card.locator('label:has-text("Nome") input').fill('Finto');
    await card.locator('label:has-text("Comando") input').fill(FINTO);
    if (process.env.SHOT) await page.screenshot({ path: path.join(SP, 'agente-impostazioni-shot.png') });
    await page.click('#ai-settings .dialog-buttons .btn-primary');
    await page.waitForSelector('#ai-settings', { state: 'detached' });
    const cfg = (await api('GET', '/api/ai/config')).json.config;
    assert.deepEqual(cfg.agenti.map((a) => [a.id, a.nome]), [['agente', 'Finto']]);
    log('agente configurato');

    // 2. Un dialogo con l'agente: commento e proposta via MCP, terminale negato.
    await page.click('.tree .row .title:text("Il rifugio")');
    await page.locator('.pane.active .cs-editor').waitFor();
    await page.click('#ai-menu .menu-button');
    await page.click('[data-action="ai-new"]');
    await page.waitForSelector('.ai-chips .ai-chip:has-text("Il rifugio")');
    await page.waitForSelector('.ai-head .ai-motore option[value="agente"]', { state: 'attached' });
    assert.ok(await page.locator('.ai-head .ai-modello').isHidden(), 'con un agente niente modello');
    await page.check('.ai-azioni input[name=modifiche]');
    await page.fill('.ai-input', 'Rileggi e proponi');
    await page.press('.ai-input', 'Enter');
    await page.waitForSelector('.ai-msg.ai-assistant:not(.ai-streaming):has-text("Permesso: no.")', { timeout: 20000 });
    assert.ok((await page.textContent('.ai-msg.ai-assistant')).includes('Commento: Commento aggiunto a b1.'));
    await page.waitForSelector('.ai-tool.ai-tool-error:has-text("permesso negato: Bash")');
    await page.waitForSelector('.ai-card-commenti:has-text("1 commento")');
    await page.waitForSelector('.ai-card-proposte:has-text("1 proposta")');
    if (process.env.SHOT) await page.screenshot({ path: path.join(SP, 'agente-shot.png') });
    log('risposta dell\'agente con commento e proposta');

    // 3. Nel testo: la proposta dell'agente, da rifare.
    await page.waitForSelector('.pane .cs-suggestion-head:has-text("con l\'AI (Finto)")');
    await page.click('.pane .cs-suggestion button:text("Chiedi di rifarla")');
    await page.waitForFunction(() => document.querySelector('.ai-input')?.value.startsWith('Rifai la proposta sul blocco che comincia con «Anna entrò nel rifugio'));
    assert.ok(await page.isChecked('.ai-azioni input[name=modifiche]'));
    await page.fill('.ai-input', '');
    log('«Chiedi di rifarla» prepara il messaggio');

    // 4. Una proposta di campo nei dettagli; il campo cambia, si accetta comunque.
    const r = await api('POST', `/api/spaces/${sp}/objects/${obj}/suggestions`, { proposte: [{ azione: 'campo', campo: 'titolo', valore: 'La baita' }] });
    assert.equal(r.status, 200, JSON.stringify(r.json));
    await page.click('.tree .row .title:text("Il rifugio")');
    await page.waitForSelector('#details .comment.suggestion .suggestion-head:has-text("cambiare il campo «Titolo»")');
    await page.waitForSelector('#details .comment.suggestion .suggestion-diff del:has-text("Il rifugio")');
    await api('POST', `/api/spaces/${sp}/ops`, { object: obj, ops: [{ op: 'set_field', field: 'titolo', value: 'Rifugio' }] });
    await page.click('#details .comment.suggestion:has-text("cambiare il campo") [data-action="suggestion-accept"]');
    await page.waitForSelector('#suggestion-field-dialog button:text("Accetta comunque")');
    await page.click('#suggestion-field-dialog button:text("Accetta comunque")');
    await page.waitForSelector('.tree .row .title:text("La baita")');
    log('proposta di campo accettata comunque');

    assert.deepEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.log('ERRORE', e.message, errs);
    await page.screenshot({ path: path.join(SP, 'agente-err.png') }).catch(() => {});
    process.exitCode = 1;
  } finally {
    await browser.close(); srv.kill();
  }
})();
