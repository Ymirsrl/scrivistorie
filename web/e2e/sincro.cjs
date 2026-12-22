// Prova nel browser della sincronizzazione (fase 10.7): due app (A e B, due «computer») e un
// server. A collega, sceglie uno spazio da sincronizzare (il portachiavi nasce lì), B collega,
// vede lo spazio sul server e lo scarica; una modifica scritta su B arriva da sola su A.
// Poi A riparte con il server spento: «Cerca il server» dice che non risponde, e appena il
// server torna A lo ritrova da sola (senza cambiare spazio) e riceve ciò che B ha scritto.
// Uso: node web/e2e/sincro.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const SERVER_BIN = path.join(path.dirname(BIN), `scrivistorie-server${path.extname(BIN)}`);
const D = (n) => path.join(SP, `sincro-${n}`);
const SHOTS = D('shots');
const SRV_PORT = 48051; const A_PORT = 48052; const B_PORT = 48053;
const SERVER = `http://localhost:${SRV_PORT}`;
const PW = 'neve sul rifugio'; const KPW = 'la frase lunga del portachiavi';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

function start(bin, args, env = {}) {
  const out = [];
  const p = spawn(bin, args, { stdio: ['ignore', 'pipe', 'pipe'], env: { ...process.env, ...env } });
  p.stdout.on('data', (d) => out.push(String(d)));
  p.stderr.on('data', () => {});
  return { p, out };
}

function grep(dir, needle) {
  const out = [];
  const walk = (d) => {
    for (const e of fs.readdirSync(d, { withFileTypes: true })) {
      const p = path.join(d, e.name);
      if (e.isDirectory()) walk(p);
      else if (fs.readFileSync(p).includes(needle)) out.push(p);
    }
  };
  if (fs.existsSync(dir)) walk(dir);
  return out;
}

(async () => {
  for (const n of ['server', 'a', 'b', 'conf-a', 'conf-b']) fs.rmSync(D(n), { recursive: true, force: true });
  fs.mkdirSync(SHOTS, { recursive: true });
  let srv = start(SERVER_BIN, ['--data', D('server'), '--bind', `127.0.0.1:${SRV_PORT}`, '--url', SERVER]);
  const startA = () => start(BIN, ['--data', D('a'), '--bind', `127.0.0.1:${A_PORT}`, '--token', 't', '--no-browser'], { XDG_CONFIG_HOME: D('conf-a'), SCRIVISTORIE_SENZA_PORTACHIAVI: '1' });
  let appA = startA();
  const appB = start(BIN, ['--data', D('b'), '--bind', `127.0.0.1:${B_PORT}`, '--token', 't', '--no-browser'], { XDG_CONFIG_HOME: D('conf-b'), SCRIVISTORIE_SENZA_PORTACHIAVI: '1' });
  await sleep(1500);
  const browser = await chromium.launch();
  const ctx = await browser.newContext({ viewport: { width: 1300, height: 850 } });
  const errs = [];
  const shot = (p, n) => p.screenshot({ path: path.join(SHOTS, `${n}.png`) });
  let A; let B;
  try {
    // Anna sul server.
    const invite = srv.out.join('').match(/http\S+\/invito\/\w+/)[0];
    const s = await ctx.newPage();
    await s.goto(invite);
    await s.fill('input[name=username]', 'anna'); await s.fill('input[name=name]', 'Anna');
    await s.fill('input[name=password]', PW); await s.fill('input[name=password2]', PW);
    await s.click('button[type=submit]');
    await s.waitForURL((u) => !u.pathname.startsWith('/invito'));

    const openSync = async (p) => {
      await p.click('.menu-brand .menu-button');
      await p.click('[data-action="sync"]');
      await p.waitForSelector('#sync-dialog .sync-body > *');
    };
    // Collega un'app: si entra di nuovo con la password, poi si conferma.
    const link = async (p, device) => {
      await openSync(p);
      await p.fill('#sync-dialog input[name=server]', SERVER);
      await p.fill('#sync-dialog input[name=dispositivo]', device);
      const [popup] = await Promise.all([ctx.waitForEvent('page'), p.click('#sync-dialog button[type=submit]')]);
      // Per ogni collegamento si entra di nuovo con la password.
      await popup.waitForURL(/\/login/);
      await popup.fill('input[name=login], input[name=username]', 'anna');
      await popup.fill('input[name=password]', PW);
      await popup.click('button[type=submit]');
      await popup.waitForSelector('button[name=scelta][value=si]');
      await popup.click('button[name=scelta][value=si]');
      await popup.waitForSelector('h2:has-text("App collegata")');
      await popup.close();
      await p.waitForSelector('#sync-dialog .sync-linked', { timeout: 15000 });
      await p.waitForSelector('#sync-dialog .sync-space-list, #sync-dialog .sync-spaces p.meta');
    };
    const row = (p, name) => p.locator('#sync-dialog .sync-space', { hasText: name });

    // A: uno spazio con un capitolo.
    A = await ctx.newPage(); A.on('pageerror', (e) => errs.push(`A: ${e.message}`));
    await A.goto(`http://127.0.0.1:${A_PORT}/?token=t`);
    await A.fill('#space-name', 'Romanzo'); await A.click('.new-space button[type=submit]'); await A.waitForURL(/\/s\//);
    const romanzo = A.url().split('/s/')[1];
    const r = A.locator(`li.space[data-space-node="${romanzo}"] .space-row`); await r.hover(); await r.locator('.add-child').click();
    await A.fill('#new-object-dialog input[name=title]', 'Capitolo primo'); await A.click('#new-object-dialog button[type=submit]');
    await A.waitForSelector('.tab.active .tab-title:text("Capitolo primo")');
    await A.locator('.pane.active .cs-editor').click();
    await A.keyboard.type('La marmotta fischiava sul ghiaione.');
    await sleep(1200);

    await link(A, 'Computer A');
    await row(A, 'Romanzo').waitFor();
    assert.ok((await row(A, 'Romanzo').textContent()).includes('solo su questo computer'));
    await shot(A, '1-spazi-di-a');
    // «Sincronizza»: senza portachiavi lo si crea (password, chiave di recupero).
    await row(A, 'Romanzo').locator('button:text-is("Sincronizza")').click();
    await A.waitForSelector('#keyring-new-dialog[open]');
    await A.fill('#keyring-new-dialog input[name=password]', KPW);
    await A.fill('#keyring-new-dialog input[name=password2]', KPW);
    await A.click('#keyring-new-dialog button[type=submit]');
    await A.waitForSelector('#recovery-dialog[open]', { timeout: 30000 });
    await A.check('#recovery-dialog input[name=salvata]');
    await A.click('#recovery-dialog .dialog-buttons .btn-primary');
    await row(A, 'Romanzo').locator('[data-sync-status="ok"]').waitFor({ timeout: 20000 });
    log('A:', (await row(A, 'Romanzo').textContent()).replace(/\s+/g, ' '));
    await shot(A, '2-sincronizzato');
    assert.deepStrictEqual(grep(path.join(D('server'), 'sync'), 'marmotta'), [], 'testo in chiaro sul server');

    // B: collega; lo spazio è sul server. Il nome si vede col portachiavi aperto.
    B = await ctx.newPage(); B.on('pageerror', (e) => errs.push(`B: ${e.message}`));
    await B.goto(`http://127.0.0.1:${B_PORT}/?token=t`);
    await B.fill('#space-name', 'Appunti di B'); await B.click('.new-space button[type=submit]'); await B.waitForURL(/\/s\//);
    await link(B, 'Computer B');
    const remote = B.locator(`#sync-dialog .sync-space[data-sync-space="${romanzo}"]`);
    await remote.waitFor();
    log('B vede:', (await remote.textContent()).replace(/\s+/g, ' '));
    await shot(B, '3-sul-server');
    await remote.locator('button:text-is("Scarica")').click();
    await B.waitForSelector('#keyring-open-dialog[open]');
    await B.fill('#keyring-open-dialog input[name=password]', KPW);
    await B.click('#keyring-open-dialog button[type=submit]');
    // Fatto: il dialogo si chiude e un avviso lo dice (1 dicembre 2026).
    await B.waitForSelector('.toast:has-text("è su questo computer")', { timeout: 20000 });
    await openSync(B);
    await row(B, 'Romanzo').locator('[data-sync-status="ok"]').waitFor({ timeout: 20000 });
    await shot(B, '4-scaricato');
    await B.click('#sync-dialog .dialog-close, #sync-dialog [aria-label="Chiudi"]').catch(() => B.keyboard.press('Escape'));
    await B.goto(`http://127.0.0.1:${B_PORT}/s/${romanzo}`);
    const tree = B.locator(`li.space[data-space-node="${romanzo}"] .tree .row .title:text-is("Capitolo primo")`);
    await tree.waitFor({ timeout: 10000 });
    await tree.click();
    await B.waitForSelector('.pane.active .cs-editor:has-text("marmotta")');

    // Una frase scritta su B arriva su A da sola (in pochi secondi).
    await B.locator('.pane.active .cs-editor').click();
    await B.keyboard.press('End');
    await B.keyboard.type(' Poi arrivò lo stambecco.');
    let arrived = false;
    for (let i = 0; i < 40 && !arrived; i += 1) {
      await sleep(500);
      arrived = grep(path.join(D('a'), 'spaces', romanzo), 'stambecco').length > 0;
    }
    assert.ok(arrived, 'la modifica di B non è arrivata su A');
    await A.waitForSelector('.pane.active .cs-editor:has-text("stambecco")', { timeout: 10000 });
    log('la modifica di B è su A, anche nell\'editor aperto');
    // Nel pannello, il segno della sincronizzazione accanto al nome.
    await A.waitForSelector(`li.space[data-space-node="${romanzo}"] .space-sync[data-sync="ok"]`, { timeout: 10000 });
    log('segno nel pannello:', await A.getAttribute(`li.space[data-space-node="${romanzo}"] .space-sync`, 'title'));
    await shot(A, '5-arrivato-su-a');

    // A riparte con il server spento (la pagina di prima si chiude: l'app sparisce sotto di lei).
    await A.close();
    srv.p.kill(); appA.p.kill(); await sleep(800);
    appA = startA(); await sleep(1500);
    A = await ctx.newPage(); A.on('pageerror', (e) => errs.push(`A: ${e.message}`));
    await A.goto(`http://127.0.0.1:${A_PORT}/s/${romanzo}`);
    await A.waitForSelector(`li.space[data-space-node="${romanzo}"]`);
    // «Cerca il server»: non risponde.
    await A.click('.menu-brand .menu-button');
    await A.click('[data-action="sync-search"]');
    await A.waitForSelector('.toast:has-text("non risponde")');
    log('server spento:', await A.textContent('.toast:has-text("non risponde")'));
    await openSync(A);
    await row(A, 'Romanzo').locator('[data-sync-status="offline"]').waitFor({ timeout: 15000 });
    log('nel dialogo:', (await row(A, 'Romanzo').locator('[data-sync-status]').textContent()).slice(0, 90));
    await shot(A, '6-server-spento');
    await A.keyboard.press('Escape');
    // B scrive mentre il server è spento; il server torna; A lo ritrova da sola.
    await B.locator('.pane.active .cs-editor').click();
    await B.keyboard.press('End');
    await B.keyboard.type(' Tornò il sole.');
    srv = start(SERVER_BIN, ['--data', D('server'), '--bind', `127.0.0.1:${SRV_PORT}`, '--url', SERVER]);
    const t0 = Date.now();
    arrived = false;
    for (let i = 0; i < 120 && !arrived; i += 1) {
      await sleep(500);
      arrived = grep(path.join(D('a'), 'spaces', romanzo), 'Tornò il sole').length > 0;
    }
    assert.ok(arrived, 'A non ha ritrovato il server');
    log(`server ritrovato da A in ${Math.round((Date.now() - t0) / 1000)} s, senza fare niente`);
    await A.click('.menu-brand .menu-button');
    await A.click('[data-action="sync-search"]');
    await A.waitForSelector('.toast:has-text("raggiungibile")');

    // «Elimina la cronologia…» dal menu ⋮ (5 dicembre 2026): dal server; qui resta.
    const capRow = A.locator(`li.space[data-space-node="${romanzo}"] .row:has(.title:text-is("Capitolo primo"))`);
    const cap = await capRow.getAttribute('data-open');
    const hist = `/api/spaces/${romanzo}/objects/${cap}/history`;
    const call = (method, url, body) => A.evaluate(async ([m, u, b]) => {
      const r = await fetch(u, { method: m, headers: { 'Content-Type': 'application/json', Authorization: 'Bearer t' }, body: b ? JSON.stringify(b) : undefined });
      return r.json();
    }, [method, url, body]);
    await call('POST', `${hist}/versions`, { name: 'Prima stesura' });
    let uso;
    for (let i = 0; i < 40; i += 1) {
      uso = await call('GET', `${hist}/uso?figli=false`);
      if (uso.revisioni_server > 0) break;
      await sleep(500);
    }
    assert.ok(uso.revisioni_server > 0, `la versione non è arrivata al server: ${JSON.stringify(uso)}`);
    await capRow.hover(); await capRow.locator('[data-row-menu]').click();
    await A.click('.row-popup button:text-is("Elimina la cronologia…")');
    await A.waitForSelector('#clear-history-dialog[open]');
    assert.ok(await A.isChecked('#clear-history-dialog [data-dove=server]'), 'in uno spazio sincronizzato si parte dal server');
    assert.match(await A.textContent('#clear-history-dialog .ch-summary'), /Sul server: (una revisione|\d+ revisioni)/);
    await shot(A, '7-elimina-cronologia');
    await A.click('#clear-history-dialog button[type=submit]');
    await A.waitForSelector('.toast:has-text("Cronologia eliminata")');
    for (let i = 0; i < 40; i += 1) {
      uso = await call('GET', `${hist}/uso?figli=false`);
      if (uso.revisioni_server === 0) break;
      await sleep(500);
    }
    assert.strictEqual(uso.revisioni_server, 0, JSON.stringify(uso));
    assert.ok(uso.revisioni > 0, 'qui la cronologia resta');
    log('cronologia eliminata dal server, qui resta:', JSON.stringify(uso));

    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    for (const [p, n] of [[A, 'errore-a'], [B, 'errore-b']]) if (p) await shot(p, n).catch(() => {});
    console.log('ERRORE', e.message, errs);
    process.exitCode = 1;
  } finally {
    await browser.close(); srv.p.kill(); appA.p.kill(); appB.p.kill();
  }
})();
