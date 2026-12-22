// Prova nel browser: due computer (due istanze) con due portachiavi creati per conto loro,
// collegati allo stesso account. Il secondo passa al portachiavi del server senza ricordarne la
// password: con la chiave di recupero e una password nuova, che arriva anche al primo.
// Uso: node web/e2e/portachiavi-diverso.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn, execFileSync } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const SERVER_BIN = path.join(path.dirname(BIN), `scrivistorie-server${path.extname(BIN)}`);
const ROOT = path.join(SP, 'portachiavi-diverso');
const SRV_DATA = path.join(ROOT, 'server');
const CONF = path.join(ROOT, 'xdg'); // la configurazione «dell'utente del sistema»: resta vuota
const SHOTS = path.join(ROOT, 'shots');
// Server su «localhost», app su «127.0.0.1»: i cookie dei due non si mescolano.
const SRV_PORT = 48151; const A_PORT = 48152; const B_PORT = 48153;
const SERVER = `http://localhost:${SRV_PORT}`;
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

async function register(ctx, link, username, name) {
  const s = await ctx.newPage();
  await s.goto(link);
  await s.fill('input[name=username]', username); await s.fill('input[name=name]', name);
  await s.fill('input[name=password]', PW); await s.fill('input[name=password2]', PW);
  await s.click('button[type=submit]');
  await s.waitForURL((u) => !u.pathname.startsWith('/invito'));
  return s;
}

(async () => {
  fs.rmSync(ROOT, { recursive: true, force: true });
  fs.mkdirSync(SHOTS, { recursive: true });
  const srv = start(SERVER_BIN, ['--data', SRV_DATA, '--bind', `127.0.0.1:${SRV_PORT}`, '--url', SERVER]);
  const env = { XDG_CONFIG_HOME: CONF, SCRIVISTORIE_SENZA_PORTACHIAVI: '1' };
  const a = start(BIN, ['--config-dir', path.join(ROOT, 'a'), '--data', path.join(ROOT, 'a-dati'), '--bind', `127.0.0.1:${A_PORT}`, '--token', 't', '--no-browser'], env);
  const b = start(BIN, ['--config-dir', path.join(ROOT, 'b'), '--data', path.join(ROOT, 'b-dati'), '--bind', `127.0.0.1:${B_PORT}`, '--token', 't', '--no-browser'], env);
  await sleep(1500);
  const browser = await chromium.launch();
  const ctx = await browser.newContext({ viewport: { width: 1300, height: 850 } });
  const errs = [];
  const shot = (p, n) => p.screenshot({ path: path.join(SHOTS, `${n}.png`) });
  const api = (page, method, url, body) => page.evaluate(async ([m, u, b]) => {
    const r = await fetch(u, { method: m, headers: { 'content-type': 'application/json' }, body: b ? JSON.stringify(b) : undefined });
    return { status: r.status, body: await r.json().catch(() => null) };
  }, [method, url, body]);
  try {
    const invite = srv.out.join('').match(/http\S+\/invito\/\w+/)[0];
    await register(ctx, invite, 'anna', 'Anna Rossi');

    // Un computer: portachiavi suo e uno spazio; poi il collegamento ad Anna.
    const open = async (port, pw) => {
      const page = await ctx.newPage();
      page.on('pageerror', (e) => errs.push(e.message));
      await page.goto(`http://127.0.0.1:${port}/?token=t`);
      await page.fill('#space-name', 'Appunti'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
      const r = await api(page, 'POST', '/api/portachiavi', { password: pw, password2: pw });
      assert.strictEqual(r.status, 200, JSON.stringify(r));
      return { page, recovery: r.body.chiave_recupero };
    };
    const link = async (page, device) => {
      await page.click('.menu-brand .menu-button');
      await page.click('[data-action="sync"]');
      await page.waitForSelector('#sync-dialog .sync-form');
      await page.fill('#sync-dialog input[name=server]', SERVER);
      await page.fill('#sync-dialog input[name=dispositivo]', device);
      const [popup] = await Promise.all([ctx.waitForEvent('page'), page.click('#sync-dialog button[type=submit]')]);
      // Per ogni collegamento si entra di nuovo con la password.
      await popup.waitForURL(/\/login/);
      await popup.fill('input[name=login], input[name=username]', 'anna');
      await popup.fill('input[name=password]', PW);
      await popup.click('button[type=submit]');
      await popup.waitForSelector('.link-code');
      await popup.click('button[name=scelta][value=si]');
      await popup.waitForSelector('h2:has-text("App collegata")');
      await popup.close();
      await page.waitForSelector('#sync-dialog .sync-linked', { timeout: 15000 });
    };
    const A = await open(A_PORT, PW);
    await link(A.page, 'Portatile');
    const B = await open(B_PORT, 'un\'altra frase del fisso');
    await link(B.page, 'Fisso');
    await B.page.waitForSelector('#sync-dialog .sync-adopt', { timeout: 15000 });
    await shot(B.page, '1-portachiavi-diverso');
    log('due portachiavi: il fisso propone di passare a quello del server');

    // Senza la password del server: la chiave di recupero e una password nuova.
    const form = B.page.locator('#sync-dialog .sync-adopt');
    await form.locator('a:has-text("Non ricordo la password")').click();
    assert.ok(await form.locator('input[name=password]').isHidden());
    await form.locator('input[name=chiave_recupero]').fill(B.recovery);
    const nuova = 'una frase nuova per tutti e due';
    await form.locator('input[name=nuova_password]').fill(nuova);
    await form.locator('input[name=nuova_password2]').fill(nuova);
    await shot(B.page, '2-chiave-di-recupero');
    await form.locator('button[type=submit]').click();
    await B.page.waitForFunction(() => /non apre/.test(document.querySelector('#sync-dialog')?.textContent || ''));
    log('la chiave di recupero del fisso non apre quello del server');
    await form.locator('input[name=chiave_recupero]').fill(A.recovery);
    await form.locator('button[type=submit]').click();
    await B.page.waitForSelector('#sync-dialog .sync-adopt', { state: 'detached', timeout: 15000 });
    await shot(B.page, '3-adottato');
    log('il fisso usa il portachiavi del server, con la password nuova');

    // La password nuova arriva al portatile.
    const kr = (d) => fs.readFileSync(path.join(ROOT, d, 'portachiavi.json'), 'utf8');
    let same = false;
    for (let i = 0; i < 40 && !same; i++) {
      await sleep(250);
      await api(A.page, 'POST', '/api/collegamento/portachiavi');
      same = kr('a') === kr('b');
    }
    assert.ok(same, 'il portatile non ha ricevuto il portachiavi con la password nuova');
    await api(A.page, 'POST', '/api/portachiavi/blocca');
    const r = await api(A.page, 'POST', '/api/portachiavi/apri', { password: nuova });
    assert.strictEqual(r.status, 204, JSON.stringify(r));
    log('il portatile si apre con la password nuova');
    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    for (const p of ctx.pages()) await shot(p, `errore-${ctx.pages().indexOf(p)}`).catch(() => {});
    console.log('ERRORE', e.message, errs);
    process.exitCode = 1;
  } finally {
    await browser.close(); srv.p.kill(); a.p.kill(); b.p.kill();
  }
})();
