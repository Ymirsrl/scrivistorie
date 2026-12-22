// Prova nel browser dei conteggi del testo: caratteri con e senza spazi e parole, nel pannello
// dei dettagli e nel file (`stats`), aggiornati mentre si scrive.
// Uso: node web/e2e/conteggi.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'conteggi-data'); const PORT = 47996;
const userSpace = (data) => fs.readdirSync(path.join(data, 'spaces'))
  .find((d) => !/"kind": "trash"/.test(fs.readFileSync(path.join(data, 'spaces', d, 'space.json'), 'utf8')));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1300, height: 800 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const file = () => {
    const dir = path.join(DATA, 'spaces', userSpace(DATA), 'objects');
    return fs.readdirSync(dir).filter((f) => f.endsWith('.json') && !f.startsWith('.')).map((f) => JSON.parse(fs.readFileSync(path.join(dir, f)))).find((x) => x.fields.titolo === 'Conti');
  };
  const shown = () => page.$$eval('#details .text-stats dd:not([data-stat=cartelle])', (d) => d.map((x) => x.textContent.trim()));
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'S'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const r = page.locator('.space-row').first(); await r.hover(); await r.locator('.add-child').click();
    await page.fill('#new-object-dialog input[name=title]', 'Conti'); await page.click('#new-object-dialog button[type=submit]');
    await page.waitForSelector('#details .text-stats');
    assert.deepStrictEqual(await shown(), ['0', '0', '0']);
    await page.locator('.pane.active .cs-editor').click();
    await page.keyboard.type("Dell'anima, non so.");
    await page.keyboard.press('Enter');
    await page.keyboard.type('Neve — sul tetto.');
    // Salvato il testo, il pannello si aggiorna da solo.
    await page.waitForFunction(() => [...document.querySelectorAll('#details .text-stats dd:not([data-stat=cartelle])')].map((d) => d.textContent.trim()).join(' ') === '36 31 6', null, { timeout: 8000 });
    // Le cartelle editoriali: 36 caratteri sono meno di una cartella, ma non zero.
    await page.waitForFunction(() => document.querySelector('#details [data-stat=cartelle]').textContent === '0,1');
    const st = file().stats;
    log('nel file:', JSON.stringify(st));
    assert.deepStrictEqual(st, { chars: 36, chars_no_spaces: 31, words: 6 });
    await page.screenshot({ path: path.join(SP, 'conteggi.png'), clip: { x: 1000, y: 40, width: 300, height: 330 } });
    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error('ERRORE', e.message, errs); process.exitCode = 1;
    await page.screenshot({ path: path.join(SP, 'conteggi.png') });
  } finally { await browser.close(); srv.kill(); }
})();
