// Prova nel browser di:
// - i modelli di impaginazione dall'app: duplicare, modificare con un errore (la riga si
//   seleziona), anteprima, il modello nuovo nell'esportazione;
// - il resoconto dell'esportazione: un'immagine a bassa risoluzione nel PDF;
// - la modalità revisione su campi e struttura: il titolo proposto dai dettagli, un capitolo
//   spostato dalla Struttura, accettati dall'autore;
// - l'archivio git: esportare, rileggere, reimportare.
// Uso: node web/e2e/modelli-revisione.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn, execFileSync } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'modelli-data'); const REPO = path.join(SP, 'modelli-archivio'); const PORT = 48091; const BASE = `http://127.0.0.1:${PORT}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  fs.rmSync(REPO, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], { stdio: 'ignore' }); await sleep(1200);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1500, height: 980 }, acceptDownloads: true });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  page.on('dialog', (d) => { errs.push(`dialogo del browser: ${d.message()}`); d.dismiss(); });
  const api = (method, url, body) => page.evaluate(async ([m, u, b]) => {
    const r = await fetch(u, { method: m, headers: { 'Content-Type': 'application/json' }, body: b ? JSON.stringify(b) : undefined });
    return { status: r.status, json: await r.json().catch(() => null) };
  }, [method, url, body]);
  const file = (sp, id) => JSON.parse(fs.readFileSync(path.join(DATA, 'spaces', sp, 'objects', `${id}.json`), 'utf8'));
  try {
    await page.goto(`${BASE}/?token=t`);
    const sp = (await api('POST', '/api/spaces', { name: 'Valle' })).json.id;
    // Un'immagine piccola (una schermata di 300 × 200 pixel) e un documento con due capitoli.
    await page.setContent('<div id="q" style="width:300px;height:200px;background:linear-gradient(90deg,#357,#d84)"></div>');
    const png = await page.locator('#q').screenshot();
    await page.goto(`${BASE}/s/${sp}`);
    const up = await page.evaluate(async ([s, bytes]) => {
      const r = await fetch(`/api/spaces/${s}/media`, { method: 'POST', headers: { 'X-File-Name': 'mappa.png' }, body: new Uint8Array(bytes) });
      return r.json();
    }, [sp, [...png]]);
    const [h1, p1, h2, p2] = ['01a1a240-0000-7000-8000-0000000000b1', '01a1a240-0000-7000-8000-0000000000b2', '01a1a240-0000-7000-8000-0000000000b3', '01a1a240-0000-7000-8000-0000000000b4'];
    const obj = (await api('POST', `/api/spaces/${sp}/objects`, { type: 'capitolo', fields: { titolo: 'La valle' }, body: [
      { id: h1, type: 'heading', level: 2, content: [{ text: 'Primo' }] },
      { id: p1, type: 'paragraph', content: [{ text: 'Testo del primo.' }] },
      { id: '01a1a240-0000-7000-8000-0000000000b9', type: 'image', src: up.src, alt: 'Mappa', size: 'full' },
      { id: h2, type: 'heading', level: 2, content: [{ text: 'Secondo' }] },
      { id: p2, type: 'paragraph', content: [{ text: 'Testo del secondo.' }] },
    ] })).json.object.id;
    await page.goto(`${BASE}/s/${sp}`);
    await page.click('.tree .row .title:text("La valle")');
    await page.locator('.pane.active .cs-editor').waitFor();

    // 1. Modelli: dal dialogo di esportazione, «Modelli…».
    await page.click('#details [data-action="export"]');
    await page.selectOption('#export-dialog select[name=format]', 'pdf');
    await page.click('#export-dialog [data-action="templates"]');
    await page.waitForSelector('#templates-dialog .tpl-list li');
    await page.click('#templates-dialog .tpl-list li:has-text("Tascabile")');
    await page.waitForFunction(() => document.querySelector('#templates-dialog input[name=name]').value.startsWith('Tascabile'));
    await page.click('#templates-dialog button:text("Duplica…")');
    await page.fill('.confirm-dialog input', 'Tascabile mio');
    await page.click('.confirm-dialog button[type=submit]');
    await page.waitForSelector('#templates-dialog .tpl-list li.selected:has-text("Tascabile mio")');
    const code = page.locator('#templates-dialog .tpl-code');
    const original = await code.inputValue();
    await code.fill(`${original}\n#nonesiste()\n`);
    await page.click('#templates-dialog button:text("Salva")');
    await page.waitForSelector('#templates-dialog .tpl-error');
    const msg = await page.textContent('#templates-dialog .tpl-error');
    assert.ok(/riga \d+/.test(msg), msg);
    await page.click('#templates-dialog .tpl-error');
    const selected = await code.evaluate((t) => t.value.slice(t.selectionStart, t.selectionEnd));
    assert.strictEqual(selected, '#nonesiste()');
    log('modello duplicato; l\'errore porta alla riga:', msg.slice(0, 60));
    await code.fill(original.replace('// descrizione:', '// descrizione: (mio)'));
    await page.click('#templates-dialog button:text("Anteprima")');
    await page.waitForSelector('#templates-dialog .tpl-page', { timeout: 20000 });
    assert.ok(await page.locator('#templates-dialog .tpl-page').count() >= 2);
    log('anteprima:', await page.locator('#templates-dialog .tpl-page').count(), 'pagine;', await page.textContent('#templates-dialog .tpl-preview .hint'));
    await page.click('#templates-dialog button:text("Salva")');
    await page.waitForSelector('#templates-dialog .tpl-status:has-text("Salvato")');
    await page.click('#templates-dialog .dialog-title-row button');
    await page.waitForFunction(() => [...document.querySelectorAll('#export-dialog select[name=template] option')].some((o) => o.textContent === 'Tascabile mio'));
    await page.selectOption('#export-dialog select[name=template]', { label: 'Tascabile mio' });

    // 2. Il resoconto: l'immagine piccola a tutta pagina è sotto i 200 dpi.
    const [dl] = await Promise.all([page.waitForEvent('download'), page.click('#export-dialog button[type=submit]')]);
    assert.ok((await dl.suggestedFilename()).endsWith('.pdf'));
    await page.waitForSelector('#export-report-dialog .report-risoluzione_insufficiente');
    const report = await page.textContent('#export-report-dialog .export-report');
    assert.ok(/Mappa.*dpi/.test(report), report);
    log('resoconto:', report.trim().replace(/\s+/g, ' ').slice(0, 110));
    await page.click('#export-report-dialog button:text("Ho capito")');

    // 3. Modalità revisione: il titolo dai dettagli diventa una proposta.
    await page.click('.pane.active [data-cmd="suggest"]');
    await page.waitForSelector('.pane-banner:has-text("Modalità revisione")');
    await page.waitForSelector('#details .details.details-review');
    const title = page.locator('#details form.field[data-field="titolo"] input[name=value]');
    await title.fill('La valle nascosta');
    await title.press('Tab');
    await page.waitForSelector('#details .field-proposal:has-text("La valle nascosta")');
    assert.strictEqual(file(sp, obj).fields.titolo, 'La valle', 'il titolo non cambia prima della decisione');
    log('titolo proposto dai dettagli');
    // Un capitolo spostato dalla Struttura: resta nell'editor, da inviare.
    const li = (t) => page.locator('#details .outline li', { hasText: t });
    await li('Secondo').dragTo(li('Primo'), { targetPosition: { x: 20, y: 2 } });
    await page.waitForSelector('.pane-banner [data-send-suggestions]', { timeout: 5000 });
    await page.click('.pane-banner [data-send-suggestions]');
    await page.waitForSelector('.cs-suggestion-spostamento');
    await page.waitForSelector('.cs-move-target');
    assert.deepStrictEqual(file(sp, obj).body.map((b) => b.id).slice(0, 2), [h1, p1], 'lo spostamento non è ancora fatto');
    log('spostamento proposto:', (await page.textContent('.cs-suggestion-spostamento .cs-suggestion-move')).trim());
    await page.click('.pane-banner [data-exit-review]');
    // L'autore accetta: il titolo e lo spostamento.
    await page.click('#details .field-proposal [data-action="suggestion-accept"]');
    await page.waitForFunction(() => document.querySelector('#details form.field[data-field="titolo"] input[name=value]').value === 'La valle nascosta', null, { timeout: 8000 });
    await page.click('.cs-suggestion-spostamento [data-suggestion-action="accept"]');
    await page.waitForFunction(() => !document.querySelector('.cs-suggestion-spostamento'), null, { timeout: 8000 });
    const order = file(sp, obj).body.map((b) => b.id);
    assert.deepStrictEqual([order[0], order[1]], [h2, p2], 'il secondo capitolo è andato prima');
    assert.strictEqual(file(sp, obj).fields.titolo, 'La valle nascosta');
    log('proposte accettate: titolo e spostamento');

    // 4. Archivio git.
    await page.click('.menu-button:text("File")'); await page.click('[data-action="git"]');
    await page.waitForSelector('#git-dialog .hint:has-text("git ")');
    await page.fill('#git-dialog input[name=cartella]', REPO);
    await page.click('#git-dialog button:text("Esporta")');
    await page.waitForSelector('#git-dialog .git-result p', { timeout: 20000 });
    log('esportazione:', await page.textContent('#git-dialog .git-result'));
    assert.ok(fs.existsSync(path.join(REPO, 'Valle', '1 La valle nascosta.md')) || fs.readdirSync(path.join(REPO, 'Valle')).some((f) => f.endsWith('La valle nascosta.md')), fs.readdirSync(path.join(REPO, 'Valle')).join(','));
    const commits = execFileSync('git', ['log', '--oneline'], { cwd: REPO }).toString().trim().split('\n');
    assert.ok(commits.length >= 2, commits.join('\n'));
    await page.fill('#git-dialog input[name=origine]', REPO);
    await page.click('#git-dialog button:text("Leggi l\'archivio")');
    await page.waitForSelector('#git-dialog .git-spaces .git-replace');
    await page.click('#git-dialog button:text("Importa")');
    await page.click('.confirm-dialog button[value=yes]');
    await page.waitForSelector('#git-dialog .git-import p:has-text("importato")');
    log('reimportato:', await page.textContent('#git-dialog .git-import p'));

    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    await page.screenshot({ path: path.join(SP, 'modelli-revisione-errore.png') }).catch(() => {});
    console.error('ERRORE', e.message, errs);
    process.exitCode = 1;
  } finally {
    await browser.close();
    srv.kill();
  }
})();
