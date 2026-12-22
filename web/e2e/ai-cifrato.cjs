// Prova nel browser dell'AI in uno spazio cifrato: la prima volta l'app spiega che cosa vuol
// dire e chiede il consenso; con il consenso il dialogo funziona e su disco i dialoghi sono
// cifrati; dal menu ⋮ dello spazio («L'AI in questo spazio…») il consenso si toglie.
// Uso: node web/e2e/ai-cifrato.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const http = require('http'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'ai-cifrato-data'); const CONF = path.join(SP, 'ai-cifrato-conf');
const PORT = 48121; const BASE = `http://127.0.0.1:${PORT}`;
const SHOTS = path.join(SP, 'ai-cifrato-shots');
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
    ricevute.push(JSON.parse(body));
    res.writeHead(200, { 'content-type': 'text/event-stream' });
    sse(res, { choices: [{ delta: { content: 'La lettera è nel cassetto.' } }] });
    sse(res, { choices: [{ delta: {}, finish_reason: 'stop' }] });
    res.end('data: [DONE]\n\n');
  });
});

function grep(dir, needle) {
  if (!fs.existsSync(dir)) return false;
  return fs.readdirSync(dir, { withFileTypes: true }).some((e) => {
    const p = path.join(dir, e.name);
    return e.isDirectory() ? grep(p, needle) : fs.readFileSync(p).includes(needle);
  });
}

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  fs.rmSync(CONF, { recursive: true, force: true });
  fs.mkdirSync(SHOTS, { recursive: true });
  await new Promise((r) => finto.listen(0, '127.0.0.1', r));
  const URL_FINTO = `http://127.0.0.1:${finto.address().port}/v1`;
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], { stdio: 'ignore', env: { ...process.env, XDG_CONFIG_HOME: CONF } }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1400, height: 950 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  page.on('dialog', (d) => { errs.push(`dialogo del browser: ${d.message()}`); d.dismiss(); });
  const api = (method, url, body) => page.evaluate(async ([m, u, b]) => {
    const r = await fetch(u, { method: m, headers: { 'Content-Type': 'application/json' }, body: b ? JSON.stringify(b) : undefined });
    return { status: r.status, json: await r.json().catch(() => null) };
  }, [method, url, body]);
  try {
    await page.goto(`${BASE}/?token=t`);
    const pw = 'la neve sul tetto della baita';
    assert.equal((await api('POST', '/api/portachiavi', { password: pw, password2: pw })).status, 200);
    const sp = (await api('POST', '/api/spaces', { name: 'Diario segreto', cifrato: true })).json.id;
    await api('POST', `/api/spaces/${sp}/objects`, { type: 'scena', fields: { titolo: 'La lettera' },
      body: [{ id: '01a1a240-0000-7000-8000-0000000000c1', type: 'paragraph', content: [{ text: 'Anna nascose la lettera nel cassetto.' }] }] });
    const put = await api('PUT', '/api/ai/config', { fornitori: [{ id: 'finto', nome: 'Finto', indirizzo: URL_FINTO }],
      predefinito: { motore: 'finto', modello: 'finto/piccolo' } });
    assert.equal(put.status, 200, JSON.stringify(put.json));
    await page.goto(`${BASE}/s/${sp}`);
    await page.click('.tree .row .title:text("La lettera")');
    await page.locator('.pane.active .cs-editor').waitFor();

    // 1. Nuovo dialogo: prima la spiegazione. Annulla: niente dialogo.
    await page.click('#ai-menu .menu-button');
    await page.click('[data-action="ai-new"]');
    await page.waitForSelector('.ai-consenso[open]');
    assert.ok(await page.locator('.ai-consenso', { hasText: 'Claude Code' }).count());
    await page.screenshot({ path: path.join(SHOTS, '1-consenso.png') });
    await page.click('.ai-consenso button[value="no"]');
    await sleep(500);
    assert.strictEqual(await page.locator('.ai-input').count(), 0, 'senza consenso nessun dialogo');
    assert.strictEqual((await api('GET', `/api/spaces/${sp}/ai/consenso`)).json.consenso, false);
    log('senza consenso: spiegazione, nessun dialogo');

    // 2. Di nuovo, con il consenso: il dialogo si apre e risponde.
    await page.click('#ai-menu .menu-button');
    await page.click('[data-action="ai-new"]');
    await page.click('.ai-consenso button[value="si"]');
    await page.waitForSelector('.ai-input');
    await page.fill('.ai-input', 'Dove sta la lettera?');
    await page.press('.ai-input', 'Enter');
    await page.waitForSelector('text=La lettera è nel cassetto.', { timeout: 15000 });
    assert.ok(JSON.stringify(ricevute[0]).includes('nel cassetto'), 'il modello ha letto il testo');
    await sleep(500);
    const aiDir = path.join(DATA, 'ai');
    for (const parola of ['cassetto', 'Dove sta la lettera']) assert.ok(!grep(aiDir, parola), `«${parola}» non è in chiaro su disco`);
    await page.screenshot({ path: path.join(SHOTS, '2-dialogo.png') });
    log('con il consenso: il dialogo risponde, su disco solo buste');

    // 3. Dal menu ⋮ dello spazio: si toglie il consenso.
    const row = page.locator(`li.space[data-space-node="${sp}"] .space-row`);
    await row.hover();
    await row.locator('[data-row-menu]').click();
    await page.click('.row-popup button:text-is("L\'AI in questo spazio…")');
    await page.waitForSelector('.ai-consenso[open]');
    await page.click('.ai-consenso button[value="si"]');
    await page.waitForSelector('.toast:has-text("non lavora più")');
    assert.strictEqual((await api('GET', `/api/spaces/${sp}/ai/consenso`)).json.consenso, false);
    log('consenso tolto dal menu dello spazio');
    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    await page.screenshot({ path: path.join(SHOTS, 'errore.png') }).catch(() => {});
    console.log('ERRORE', e.message, errs);
    process.exitCode = 1;
  } finally {
    await browser.close(); srv.kill(); finto.close();
  }
})();
