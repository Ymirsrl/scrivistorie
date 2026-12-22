// Prova nel browser del collegamento tra l'app e il server (fase 10.7): dall'app si chiede il
// codice, il server si apre in un'altra scheda (accesso, conferma con il codice), l'app si
// accorge da sola di essere collegata; prova, profilo sul server con il dispositivo, scollega.
// Uso: node web/e2e/collega.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const SERVER_BIN = path.join(path.dirname(BIN), `scrivistorie-server${path.extname(BIN)}`);
const SRV_DATA = path.join(SP, 'collega-server'); const APP_DATA = path.join(SP, 'collega-app');
const CONF = path.join(SP, 'collega-config'); const SHOTS = path.join(SP, 'collega-shots');
// Server su «localhost», app su «127.0.0.1»: i cookie dei due non si mescolano.
const SRV_PORT = 48041; const APP_PORT = 48042;
const SERVER = `http://localhost:${SRV_PORT}`; const APP = `http://127.0.0.1:${APP_PORT}`;
const PW = 'neve sul rifugio';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

function start(bin, args, env = {}) {
  const out = [];
  const p = spawn(bin, args, { stdio: ['ignore', 'pipe', 'pipe'], env: { ...process.env, ...env } });
  p.stdout.on('data', (d) => out.push(String(d)));
  p.stderr.on('data', () => {});
  return { p, out };
}

(async () => {
  for (const d of [SRV_DATA, APP_DATA, CONF]) fs.rmSync(d, { recursive: true, force: true });
  fs.mkdirSync(SHOTS, { recursive: true });
  const srv = start(SERVER_BIN, ['--data', SRV_DATA, '--bind', `127.0.0.1:${SRV_PORT}`, '--url', SERVER]);
  const app = start(BIN, ['--data', APP_DATA, '--bind', `127.0.0.1:${APP_PORT}`, '--token', 't', '--no-browser'],
    { XDG_CONFIG_HOME: CONF, SCRIVISTORIE_SENZA_PORTACHIAVI: '1' });
  await sleep(1500);
  const browser = await chromium.launch();
  const ctx = await browser.newContext({ viewport: { width: 1300, height: 850 } });
  const page = await ctx.newPage();
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const shot = (p, n) => p.screenshot({ path: path.join(SHOTS, `${n}.png`) });
  try {
    // Anna ha un account sul server (dall'invito del primo amministratore).
    const invite = srv.out.join('').match(/http\S+\/invito\/\w+/)[0];
    const s = await ctx.newPage();
    await s.goto(invite);
    await s.fill('input[name=username]', 'anna'); await s.fill('input[name=name]', 'Anna Rossi');
    await s.fill('input[name=password]', PW); await s.fill('input[name=password2]', PW);
    await s.click('button[type=submit]');
    await s.waitForURL((u) => !u.pathname.startsWith('/invito'));
    await s.click('form[action="/logout"] button').catch(() => {});
    await ctx.clearCookies({ domain: 'localhost' });
    await s.close();

    // Nell'app: uno spazio, poi «Sincronizzazione…» dal menu Scrivistorie.
    await page.goto(`${APP}/?token=t`);
    // Senza ancora nessuno spazio ci si collega dalla pagina iniziale (un telefono nuovo).
    await page.click('.home-sync button');
    await page.waitForSelector('#sync-dialog .sync-form');
    await page.keyboard.press('Escape');
    await page.fill('#space-name', 'Romanzo'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    await page.click('.menu-brand .menu-button');
    await page.click('[data-action="sync"]');
    await page.waitForSelector('#sync-dialog .sync-form');
    const proposed = await page.inputValue('#sync-dialog input[name=dispositivo]');
    log('nome proposto:', proposed);
    assert.match(proposed, /^Scrivistorie su /);
    // Un indirizzo dove non c'è niente: l'errore nel dialogo.
    await page.fill('#sync-dialog input[name=server]', 'http://127.0.0.1:9');
    await page.click('#sync-dialog button[type=submit]');
    await page.waitForSelector('#sync-dialog .dialog-error:not([hidden])');
    log('errore:', await page.textContent('#sync-dialog .dialog-error'));
    await page.fill('#sync-dialog input[name=server]', SERVER);
    await page.fill('#sync-dialog input[name=dispositivo]', 'Portatile di Anna');
    await shot(page, '1-collega');
    const [popup] = await Promise.all([ctx.waitForEvent('page'), page.click('#sync-dialog button[type=submit]')]);
    await page.waitForSelector('#sync-dialog [data-link-code]');
    const code = await page.getAttribute('#sync-dialog [data-link-code]', 'data-link-code');
    log('codice nell\'app:', code);
    await shot(page, '2-codice');

    // La scheda del server: prima l'accesso, poi la conferma con lo stesso codice.
    await popup.waitForURL(/\/login/);
    await popup.fill('input[name=login], input[name=username]', 'anna');
    await popup.fill('input[name=password]', PW);
    await popup.click('button[type=submit]');
    await popup.waitForSelector('.link-code');
    assert.strictEqual((await popup.textContent('.link-code')).trim(), code);
    assert.ok((await popup.textContent('.lead')).includes('Portatile di Anna'));
    await shot(popup, '3-conferma-sul-server');
    await popup.click('button[name=scelta][value=si]');
    await popup.waitForSelector('h2:has-text("App collegata")');

    // L'app se ne accorge da sola.
    await page.waitForSelector('#sync-dialog .sync-linked', { timeout: 15000 });
    await page.waitForSelector('#sync-dialog .sync-check:has-text("Il server risponde")');
    const text = await page.textContent('#sync-dialog .sync-linked');
    log('nell\'app:', text.replace(/\s+/g, ' ').slice(0, 160));
    assert.ok(text.includes('Anna Rossi') && text.includes(SERVER));
    await shot(page, '4-collegata');

    // Sul server, nel profilo: il dispositivo.
    await popup.goto(`${SERVER}/profilo`);
    await popup.waitForSelector('.people-name:has-text("Portatile di Anna")');
    await shot(popup, '5-profilo');

    // Scollega: chiede conferma, poi torna il modulo; sul server il dispositivo non c'è più.
    await page.click('#sync-dialog button:text-is("Scollega")');
    await page.click('.confirm-dialog button[value=yes]');
    await page.waitForSelector('#sync-dialog .sync-form');
    await popup.reload();
    await popup.waitForSelector('h3:has-text("dispositivi")');
    await sleep(500);
    assert.strictEqual(await popup.locator('.people-name:has-text("Portatile di Anna")').count(), 0);
    assert.ok(!fs.existsSync(path.join(CONF, 'scrivistorie', 'sincronizzazione.json')));

    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    await shot(page, 'errore').catch(() => {});
    console.log('ERRORE', e.message, errs);
    process.exitCode = 1;
  } finally {
    await browser.close(); srv.p.kill(); app.p.kill();
  }
})();
