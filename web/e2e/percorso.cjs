// Prova nel browser (Playwright). Uso: node web/e2e/percorso.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs');
const path = require('path');
const { spawn } = require('child_process');

const SP = process.argv[2];
const BIN = process.argv[3];
const DATA = path.join(SP, 'e2e-data');
const PORT = 47400 + Math.floor(Math.random() * 100);
const BASE = `http://127.0.0.1:${PORT}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

function objectFiles() {
  const spaces = path.join(DATA, 'spaces');
  const out = [];
  for (const s of fs.readdirSync(spaces)) {
    const dir = path.join(spaces, s, 'objects');
    if (!fs.existsSync(dir)) continue;
    for (const f of fs.readdirSync(dir)) if (f.endsWith('.json')) out.push(path.join(dir, f));
  }
  return out;
}
const readObjects = () => objectFiles().map((f) => ({ file: f, json: JSON.parse(fs.readFileSync(f, 'utf8')) }));

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 'tok'], { stdio: ['ignore', 'pipe', 'pipe'] });
  let srvLog = '';
  srv.stdout.on('data', (d) => (srvLog += d));
  srv.stderr.on('data', (d) => (srvLog += d));
  await sleep(1200);
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const errors = [];
  page.on('console', (m) => { if (m.type() === 'error') errors.push(m.text()); });
  page.on('pageerror', (e) => errors.push(String(e)));
  try {
    await page.goto(`${BASE}/?token=tok`);
    await page.fill('#space-name', 'Il rifugio');
    await page.click('.new-space button[type=submit]');
    await page.waitForURL(/\/s\//);
    log('spazio creato', page.url());

    async function newObject(type, title) {
      const sr = page.locator('.space-row', { hasText: 'Il rifugio' }).first();
      await sr.hover();
      await sr.locator('.add-child').click();
      await page.selectOption('#new-object-dialog select[name=type]', type);
      await page.fill('#new-object-dialog input[name=title]', title);
      await page.click('#new-object-dialog button[type=submit]');
      await page.waitForSelector(`.tab.active .tab-title:text("${title}")`, { timeout: 5000 });
    }
    await newObject('personaggio', 'Anna');
    await newObject('scena', "L'arrivo");
    log('oggetti creati e aperti');
    await page.waitForSelector('.tree .row .title:text("Anna")');

    const ed = page.locator('.pane.active .cs-editor');
    await ed.click();
    await page.keyboard.type('Quando [[Ann');
    await page.waitForSelector('.refmenu-item:not(.create)', { timeout: 5000 });
    const firstItem = await page.textContent('.refmenu-item.selected .refmenu-title');
    log('menu riferimenti, prima voce:', firstItem);
    await page.keyboard.press('Enter');
    await page.keyboard.type('entrò nel rifugio.');
    await page.keyboard.press('Enter');
    await page.keyboard.type('Il fuoco era spento.');
    // Riferimento creato al volo
    await page.keyboard.press('Enter');
    await page.keyboard.type('Fuori aspettava [[Marco');
    await page.waitForSelector('.refmenu-item.create');
    await page.click('.refmenu-item.create >> nth=0');
    await page.waitForSelector('.cs-editor .cs-ref:text("Marco")');
    await page.keyboard.type('al freddo.');
    await page.waitForSelector('.pane.active .pane-status[data-status="saved"]', { timeout: 8000 });

    const objs = readObjects();
    const anna = objs.find((o) => o.json.fields && o.json.fields.nome === 'Anna');
    const marco = objs.find((o) => o.json.fields && o.json.fields.nome === 'Marco');
    const scena = objs.find((o) => o.json.type === 'scena');
    const body = scena.json.body;
    log('blocchi della scena su disco:', body.length, body.map((b) => b.content.map((s) => s.text ?? `[${s.anchor}]`).join('')));
    if (!marco) throw new Error('Marco non creato');
    const refs = body.flatMap((b) => b.content.filter((s) => s.ref)).map((s) => s.ref);
    if (!refs.includes(anna.json.id) || !refs.includes(marco.json.id)) throw new Error('riferimenti mancanti nel file');
    if (new Set(body.map((b) => b.id)).size !== body.length) throw new Error('id duplicati');

    // Dettagli: backlink di Anna dopo il clic sul riferimento.
    await page.click('.cs-editor .cs-ref:text("Anna")');
    await page.waitForSelector('.tab.active .tab-title:text("Anna")');
    await page.waitForSelector('#details .details-head h2:text("Anna")');
    await page.waitForSelector('#details a:text("L\'arrivo")', { timeout: 5000 });
    log('backlink di Anna visibile nei dettagli');

    // Pannello accanto con Ctrl+clic sull'albero.
    await page.click('.tree .row .title:text("L\'arrivo")', { modifiers: ['Control'] });
    await page.waitForFunction(() => document.querySelectorAll('.pane').length === 2);
    log('due pannelli affiancati');

    // Stesso oggetto in due pannelli: apri la scena anche nel primo.
    await page.locator('.pane').nth(0).locator('.tab-title').first().click();
    await page.locator('.pane').nth(0).click({ position: { x: 50, y: 50 } });
    await page.click('.tree .row .title:text("L\'arrivo")');
    await page.waitForFunction(() => document.querySelectorAll('.pane .cs-editor').length === 2);
    const left = page.locator('.pane').nth(0).locator('.cs-editor');
    await left.click();
    await page.keyboard.press('Control+End');
    await page.keyboard.type(' Nevicava.');
    await page.waitForFunction(() => document.querySelectorAll('.pane')[1].querySelector('.cs-editor').textContent.includes('Nevicava.'));
    log('modifica riflessa nell\'altro pannello');
    await page.waitForSelector('.pane.active .pane-status[data-status="saved"]', { timeout: 8000 });

    // Modifica esterna del file.
    const sf = readObjects().find((o) => o.json.type === 'scena');
    const txt = fs.readFileSync(sf.file, 'utf8').replace('Il fuoco era spento.', 'Il fuoco ardeva ancora.');
    fs.writeFileSync(sf.file, txt);
    await page.waitForFunction(() => [...document.querySelectorAll('.cs-editor')].every((e) => e.textContent.includes('ardeva ancora')), null, { timeout: 8000 });
    log('modifica esterna arrivata in entrambi gli editor');

    // Campo modificato dai dettagli → titolo della scheda.
    await page.fill('#details .field input[name=value] >> nth=0', "L'arrivo al rifugio");
    await page.press('#details .field input[name=value] >> nth=0', 'Tab');
    await page.waitForSelector('.tab-title:text("L\'arrivo al rifugio")', { timeout: 5000 });
    log('titolo cambiato dal pannello dettagli');

    // Ricerca.
    await page.keyboard.press('Control+k');
    await page.fill('#search-input', 'neve');
    await sleep(300);
    await page.fill('#search-input', 'nevic');
    await page.waitForSelector('#search-results mark', { timeout: 5000 });
    log('ricerca:', (await page.textContent('#search-results .hit-snippet')).trim());

    await page.click('.view-tabs [data-view="tree"]');
    await sleep(400);
    await page.screenshot({ path: path.join(SP, 'e2e', 'interfaccia.png') });

    // Ricarica: la disposizione dei pannelli resta.
    await page.reload();
    await page.waitForFunction(() => document.querySelectorAll('.pane .cs-editor').length >= 1);
    log('dopo il ricaricamento, pannelli:', await page.locator('.pane').count());
  } catch (e) {
    console.error('ERRORE:', e.message);
    await page.screenshot({ path: path.join(SP, 'e2e', 'errore.png') });
    process.exitCode = 1;
  } finally {
    if (errors.length) console.log('errori della console:', errors);
    await browser.close();
    srv.kill();
    if (process.exitCode) console.log(srvLog.split('\n').slice(-15).join('\n'));
  }
})();
