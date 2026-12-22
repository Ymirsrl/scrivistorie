// Prova nel browser di due istanze dell'app sullo stesso computer, ognuna con la sua cartella
// di configurazione (`--config-dir`), collegate allo stesso server con due account diversi.
// La seconda, nella pagina del codice, passa da Anna a Bruno con «Entra con un altro account».
// Uso: node web/e2e/due-istanze.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn, execFileSync } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const SERVER_BIN = path.join(path.dirname(BIN), `scrivistorie-server${path.extname(BIN)}`);
const ROOT = path.join(SP, 'due-istanze');
const SRV_DATA = path.join(ROOT, 'server');
const CONF = path.join(ROOT, 'xdg'); // la configurazione «dell'utente del sistema»: resta vuota
const SHOTS = path.join(ROOT, 'shots');
// Server su «localhost», app su «127.0.0.1»: i cookie dei due non si mescolano.
const SRV_PORT = 48141; const A_PORT = 48142; const B_PORT = 48143;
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
  const a = start(BIN, ['--config-dir', path.join(ROOT, 'anna'), '--data', path.join(ROOT, 'anna-dati'), '--bind', `127.0.0.1:${A_PORT}`, '--token', 't', '--no-browser'], env);
  const b = start(BIN, ['--config-dir', path.join(ROOT, 'bruno'), '--data', path.join(ROOT, 'bruno-dati'), '--bind', `127.0.0.1:${B_PORT}`, '--token', 't', '--no-browser'], env);
  await sleep(1500);
  const browser = await chromium.launch();
  const ctx = await browser.newContext({ viewport: { width: 1300, height: 850 } });
  const errs = [];
  const shot = (p, n) => p.screenshot({ path: path.join(SHOTS, `${n}.png`) });
  try {
    // Anna (dall'invito stampato all'avvio) resta dentro al server in questo browser; Bruno si
    // iscrive da un altro browser.
    const invite = srv.out.join('').match(/http\S+\/invito\/\w+/)[0];
    await register(ctx, invite, 'anna', 'Anna Rossi');
    const other = await browser.newContext();
    const out = execFileSync(SERVER_BIN, ['--data', SRV_DATA, '--url', SERVER, 'utenti', 'invito'], { encoding: 'utf8' });
    await register(other, out.match(/http\S+\/invito\/\w+/)[0], 'bruno', 'Bruno Bianchi');
    await other.close();

    // Collega un'istanza: la scheda del server si apre; `as` decide chi conferma.
    const link = async (port, device, as) => {
      const page = await ctx.newPage();
      page.on('pageerror', (e) => errs.push(e.message));
      await page.goto(`http://127.0.0.1:${port}/?token=t`);
      await page.fill('#space-name', `Spazio di ${as}`); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
      await page.click('.menu-brand .menu-button');
      await page.click('[data-action="sync"]');
      await page.waitForSelector('#sync-dialog .sync-form');
      await page.fill('#sync-dialog input[name=server]', SERVER);
      await page.fill('#sync-dialog input[name=dispositivo]', device);
      const [popup] = await Promise.all([ctx.waitForEvent('page'), page.click('#sync-dialog button[type=submit]')]);
      await page.waitForSelector('#sync-dialog [data-link-code]');
      // Si entra sempre di nuovo con la password, anche se il browser era già dentro (come
      // Anna, quando collega Bruno): la sessione di prima si chiude.
      await popup.waitForURL(/\/login/);
      assert.ok(await popup.isVisible('p[role=status]'), 'la nota del perché');
      if (as === 'bruno') await shot(popup, '1-di-nuovo-accesso');
      await popup.fill('input[name=login], input[name=username]', as);
      await popup.fill('input[name=password]', PW);
      await popup.click('button[type=submit]');
      await popup.waitForSelector('.link-code');
      assert.ok((await popup.textContent('.lead')).includes(as), await popup.textContent('.lead'));
      await popup.click('button[name=scelta][value=si]');
      await popup.waitForSelector('h2:has-text("App collegata")');
      await page.waitForSelector('#sync-dialog .sync-linked', { timeout: 15000 });
      return page;
    };
    const pa = await link(A_PORT, 'Istanza di Anna', 'anna');
    const pb = await link(B_PORT, 'Istanza di Bruno', 'bruno');
    assert.ok((await pb.textContent('#sync-dialog .sync-linked')).includes('Bruno Bianchi'));
    await shot(pb, '2-bruno-collegato');
    // Anna è ancora Anna: la seconda istanza non ha toccato la prima.
    await pa.reload();
    await pa.click('.menu-brand .menu-button');
    await pa.click('[data-action="sync"]');
    await pa.waitForSelector('#sync-dialog .sync-linked');
    assert.ok((await pa.textContent('#sync-dialog .sync-linked')).includes('Anna Rossi'));
    log('due istanze, due account: Anna e Bruno');

    // Ognuna nella sua cartella; niente nella configurazione dell'utente del sistema.
    const user = (d) => JSON.parse(fs.readFileSync(path.join(ROOT, d, 'sincronizzazione.json'), 'utf8')).utente.username;
    log('collegamenti:', user('anna'), '/', user('bruno'));
    assert.deepStrictEqual([user('anna'), user('bruno')], ['anna', 'bruno']);
    assert.ok(!fs.existsSync(path.join(CONF, 'scrivistorie', 'sincronizzazione.json')));
    // Sul server, due dispositivi su due account.
    const devices = (await (await ctx.request.get(`${SERVER}/api/account`)).json()).keys.filter((k) => k.device).map((k) => k.name);
    assert.deepStrictEqual(devices, ['Istanza di Bruno']);
    log('collegamenti nelle cartelle delle istanze, non nella configurazione del sistema');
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
