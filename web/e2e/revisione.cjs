// Prova nel browser della revisione (fase 9.3 e 9.4):
// - unione guidata dei conflitti: modifiche in punti diversi si uniscono da sole; la stessa
//   parola cambiata da entrambi si sceglie nel dialogo;
// - modalità revisione: le modifiche diventano suggerimenti, visibili nel testo, accettati o
//   rifiutati; un suggerimento su un testo cambiato si unisce;
// - versioni: rinomina, esporta, elimina.
// Uso: node web/e2e/revisione.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'revisione-data'); const PORT = 48047; const BASE = `http://127.0.0.1:${PORT}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1400, height: 950 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  page.on('dialog', (d) => { errs.push(`dialogo del browser: ${d.message()}`); d.dismiss(); });
  const api = (method, url, body) => page.evaluate(async ([m, u, b]) => {
    const r = await fetch(u, { method: m, headers: { 'Content-Type': 'application/json' }, body: b ? JSON.stringify(b) : undefined });
    return { status: r.status, json: await r.json().catch(() => null) };
  }, [method, url, body]);
  const editor = () => page.locator('.pane.active .cs-editor');
  const fileText = (sp, id) => JSON.parse(fs.readFileSync(path.join(DATA, 'spaces', sp, 'objects', `${id}.json`), 'utf8')).body.map((b) => (b.content || []).map((s) => s.text || '').join('')).join(' | ');
  try {
    await page.goto(`${BASE}/?token=t`);
    const sp = (await api('POST', '/api/spaces', { name: 'Revisione' })).json.id;
    const pid = '01a1a240-0000-7000-8000-0000000000a1';
    const obj = (await api('POST', `/api/spaces/${sp}/objects`, { type: 'scena', fields: { titolo: 'Il rifugio' },
      body: [{ id: pid, type: 'paragraph', content: [{ text: 'Anna entrò nel rifugio. Il fuoco era spento.' }] }] })).json.object.id;
    const other = async (text) => {
      const fresh = (await api('GET', `/api/spaces/${sp}/objects/${obj}`)).json;
      const r = await api('POST', `/api/spaces/${sp}/ops`, { object: obj, ops: [{ op: 'update_block', id: pid, base: fresh.hashes[pid], block: { id: pid, type: 'paragraph', content: [{ text }] } }] });
      assert.equal(r.status, 200);
    };
    await page.goto(`${BASE}/s/${sp}`);
    await page.click('.tree .row .title:text("Il rifugio")');
    await editor().waitFor();

    // 1. Conflitto con modifiche in punti diversi: si uniscono da sole.
    await editor().locator('p').first().click();
    await page.keyboard.press('Home');
    for (let i = 0; i < 'Anna entrò'.length; i++) await page.keyboard.press('ArrowRight');
    await page.keyboard.type(' piano');
    await other('Anna entrò nel rifugio. Il fuoco era ormai spento.');
    await page.waitForSelector('.pane-banner [data-merge]', { timeout: 8000 });
    await page.click('.pane-banner [data-merge]');
    await page.waitForSelector('.toast:has-text("Modifiche unite")');
    await page.waitForFunction(() => document.querySelector('.pane.active .pane-status').dataset.status === 'saved', null, { timeout: 8000 });
    assert.equal(fileText(sp, obj), 'Anna entrò piano nel rifugio. Il fuoco era ormai spento.');
    log('conflitto in punti diversi: unito da solo');

    // 2. La stessa parola cambiata da entrambi: si sceglie.
    await editor().locator('p').first().click();
    await page.keyboard.press('End');
    for (let i = 0; i < 'spento.'.length; i++) await page.keyboard.press('Shift+ArrowLeft');
    await page.keyboard.type('acceso.');
    await other('Anna entrò piano nel rifugio. Il fuoco era ormai morto.');
    await page.waitForSelector('.pane-banner [data-merge]', { timeout: 8000 });
    await page.click('.pane-banner [data-merge]');
    await page.waitForSelector('#merge-dialog .merge-choice');
    const labels = await page.locator('#merge-dialog .merge-choice button').allTextContents();
    log('scelte:', labels.join(' | '));
    await page.locator('#merge-dialog .merge-choice button[data-choice="theirs"]').first().click();
    await page.click('#merge-dialog [data-merge-apply]');
    await page.waitForFunction(() => document.querySelector('.pane.active .pane-status').dataset.status === 'saved', null, { timeout: 8000 });
    assert.equal(fileText(sp, obj), 'Anna entrò piano nel rifugio. Il fuoco era ormai morto.');
    log('conflitto sulla stessa parola: scelta la versione salvata');

    // 3. Modalità revisione: la modifica diventa un suggerimento, visibile nel testo.
    await page.click('.pane.active [data-cmd="suggest"]');
    await page.waitForSelector('.pane-banner:has-text("Modalità revisione")');
    await editor().locator('p').first().click();
    await page.keyboard.press('End');
    await page.keyboard.type(' Fuori nevicava.');
    await page.waitForSelector('.pane-banner [data-send-suggestions]', { timeout: 5000 });
    await sleep(300);
    assert.equal(fileText(sp, obj), 'Anna entrò piano nel rifugio. Il fuoco era ormai morto.', 'in modalità revisione non si scrive');
    await page.click('.pane-banner [data-send-suggestions]');
    await page.waitForSelector('.pane.active .cs-suggestion ins:has-text("Fuori nevicava")');
    assert.ok(!(await editor().locator('p').first().textContent()).includes('nevicava'), 'il testo torna quello salvato');
    await page.waitForSelector('#details .comment.suggestion .suggestion-diff ins:has-text("nevicava")');
    log('suggerimento inviato: si vede nel testo e nei dettagli');
    // Esce dalla modalità revisione e accetta dal testo.
    await page.click('.pane-banner [data-exit-review]');
    await page.click('.pane.active .cs-suggestion [data-suggestion-action="accept"]');
    await page.waitForSelector('.toast:has-text("Suggerimento accettato")');
    await page.waitForFunction(() => document.querySelector('.pane.active .cs-editor').textContent.includes('Fuori nevicava'), null, { timeout: 5000 });
    assert.equal(await page.locator('.pane.active .cs-suggestion').count(), 0);
    assert.ok(fileText(sp, obj).endsWith('Fuori nevicava.'));
    log('suggerimento accettato dal testo');

    // 4. Un suggerimento su un testo cambiato nel frattempo: si unisce da solo, poi si rifiuta un altro.
    const view = (await api('GET', `/api/spaces/${sp}/objects/${obj}`)).json;
    const prima = view.object.body[0];
    const dopo = { ...prima, content: [{ text: prima.content[0].text.replace('Anna', 'La giovane Anna') }] };
    const s1 = await api('POST', `/api/spaces/${sp}/objects/${obj}/suggestions`, { proposte: [{ azione: 'modifica', blocco: pid, base: view.hashes[pid], prima, dopo }] });
    assert.equal(s1.status, 200);
    await other(prima.content[0].text.replace('Fuori nevicava.', 'Fuori nevicava forte.'));
    await page.waitForSelector('#details .comment.suggestion [data-action="suggestion-accept"]');
    await page.click('#details .comment.suggestion [data-action="suggestion-accept"]');
    await page.waitForSelector('.toast:has-text("unito al testo attuale")');
    await page.waitForFunction(() => document.querySelector('.pane.active .cs-editor').textContent.includes('La giovane Anna'), null, { timeout: 5000 });
    assert.ok(fileText(sp, obj).includes('La giovane Anna') && fileText(sp, obj).includes('nevicava forte'));
    log('suggerimento su un testo cambiato: unito e accettato');
    const v2 = (await api('GET', `/api/spaces/${sp}/objects/${obj}`)).json;
    await api('POST', `/api/spaces/${sp}/objects/${obj}/suggestions`, { proposte: [{ azione: 'eliminazione', blocco: pid, base: v2.hashes[pid] }] });
    await page.waitForSelector('#details .comment.suggestion [data-action="suggestions-reject-all"], #details [data-action="suggestions-reject-all"]');
    await page.click('#details [data-action="suggestions-reject-all"]');
    await page.waitForSelector('.toast:has-text("1 suggerimento rifiutato")');
    await page.waitForSelector('#details .comment.suggestion .suggestion-head:has-text("Rifiutato")');
    assert.ok(fileText(sp, obj).includes('La giovane Anna'), 'il blocco non è stato eliminato');
    log('suggerimento rifiutato: resta archiviato');

    // 5. Versioni: salva, rinomina, esporta, elimina.
    await page.click('#details [data-action=history]');
    await page.click('#history-dialog .history-top button');
    await page.fill('#history-dialog input[name=name]', 'Bozza');
    await page.click('#history-dialog .history-version-form button[type=submit]');
    await page.locator('#history-dialog .history-named').first().click();
    await page.click('#history-dialog [data-rename-version]');
    await page.fill('#history-dialog .history-rename input[name=name]', 'Prima stesura');
    await page.click('#history-dialog .history-rename button[type=submit]');
    await page.waitForSelector('#history-dialog .history-named .history-label:text("★ Prima stesura")');
    await page.click('#history-dialog [data-export-rev]');
    await page.waitForSelector('#export-dialog[open]');
    assert.ok((await page.textContent('#export-dialog .dialog-parent strong')).includes('Prima stesura'));
    await page.check('#export-dialog input[name=format][value=md]').catch(() => page.selectOption('#export-dialog select[name=format]', 'md'));
    const [dl] = await Promise.all([page.waitForEvent('download'), page.click('#export-dialog button[type=submit]')]);
    const md = fs.readFileSync(await dl.path(), 'utf8');
    assert.ok(md.includes('La giovane Anna'), md);
    log('versione esportata:', dl.suggestedFilename());
    await page.click('#history-dialog [data-delete-version]');
    await page.click('#history-dialog .history-confirm button:text("Elimina")');
    await page.waitForSelector('.toast:has-text("Versione «Prima stesura» eliminata")');
    assert.equal(await page.locator('#history-dialog .history-named').count(), 0);
    log('versione rinominata, esportata ed eliminata');
    assert.deepEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error(e);
    await page.screenshot({ path: path.join(SP, 'revisione.png') }).catch(() => {});
    process.exitCode = 1;
  } finally {
    await browser.close(); srv.kill();
  }
})();
