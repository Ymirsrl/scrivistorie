// Prova nel browser del server: primo amministratore dall'invito stampato all'avvio, invito di
// un secondo utente, pagina dell'account (nel browser solo l'account: gli spazi stanno
// nell'app, dal 3 dicembre 2026), mail, uscita e rientro.
// Uso: node web/e2e/utenti.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
// Il server per più persone è l'eseguibile accanto all'app: scrivistorie-server.
const SERVER_BIN = path.join(path.dirname(BIN), `scrivistorie-server${path.extname(BIN)}`);
const DATA = path.join(SP, 'utenti-data'); const PORT = 47981; const BASE = `http://127.0.0.1:${PORT}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

/** Avvia il server e restituisce il processo e ciò che ha stampato. */
async function start(args) {
  const out = [];
  const srv = spawn(SERVER_BIN, [...args, '--data', DATA], { stdio: ['ignore', 'pipe', 'pipe'] });
  srv.stdout.on('data', (d) => out.push(String(d)));
  srv.stderr.on('data', () => {});
  await sleep(1200);
  return { srv, out };
}

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const { srv, out } = await start(['--bind', `127.0.0.1:${PORT}`, '--url', BASE]);
  const link = out.join('').match(/http\S+\/invito\/\w+/)[0];
  log('invito del primo amministratore stampato all\'avvio');

  const browser = await chromium.launch();
  const anna = await (await browser.newContext({ viewport: { width: 1300, height: 900 } })).newPage();
  const bruno = await (await browser.newContext({ viewport: { width: 1300, height: 900 } })).newPage();
  const errs = []; for (const p of [anna, bruno]) p.on('pageerror', (e) => errs.push(e.message));
  try {
    // Senza accesso si finisce al login.
    await anna.goto(`${BASE}/`); await anna.waitForURL(/\/login/);
    // Il primo amministratore nasce dall'invito.
    await anna.goto(link);
    await anna.fill('input[name=username]', 'anna'); await anna.fill('input[name=name]', 'Anna Rossi');
    await anna.fill('input[name=email]', 'Anna@Esempio.it');
    await anna.fill('input[name=password]', 'password1234'); await anna.fill('input[name=password2]', 'password1234');
    await anna.click('button[type=submit]');
    await anna.waitForSelector('.auth-error:has-text("più usate")');
    assert.equal(await anna.inputValue('input[name=email]'), 'Anna@Esempio.it', 'i campi restano');
    await anna.fill('input[name=password]', 'neve sul rifugio'); await anna.fill('input[name=password2]', 'neve sul rifugio!');
    await anna.click('button[type=submit]');
    await anna.waitForSelector('.auth-error:has-text("non coincidono")');
    await anna.fill('input[name=password]', 'neve sul rifugio'); await anna.fill('input[name=password2]', 'neve sul rifugio');
    await anna.click('button[type=submit]');
    // La pagina iniziale: come collegare l'app, niente spazi né editor.
    await anna.waitForSelector('.home-user:has-text("Anna Rossi")');
    assert.equal(await anna.textContent('.home-server-url'), BASE);
    assert.equal(await anna.locator('.space-list, .cs-editor, .home-folder').count(), 0, 'niente spazi nel browser');
    assert.ok(await anna.isVisible('[data-action=shutdown]'), 'l\'amministratore spegne il server');
    for (const p of ['/api/spaces', '/app', '/s/0193']) {
      assert.equal((await anna.goto(`${BASE}${p}`)).status(), 404, p);
    }
    await anna.goto(`${BASE}/`);
    log('Anna è amministratrice; nel browser solo l\'account');

    // Un invito per Bruno dal dialogo Utenti.
    await anna.click('[data-action=users]');
    await anna.click('#users-dialog button:text("Crea un invito")');
    const invite = await anna.inputValue('#users-dialog .people-secret');
    assert.match(invite, /\/invito\//);
    await anna.click('#users-dialog [aria-label=Chiudi]');
    await bruno.goto(invite);
    await bruno.fill('input[name=username]', 'Bruno'); await bruno.fill('input[name=password]', 'una baita in quota'); await bruno.fill('input[name=password2]', 'una baita in quota');
    await bruno.click('button[type=submit]');
    await bruno.waitForSelector('.home-user:has-text("bruno")');
    assert.equal(await bruno.locator('[data-action=users], [data-action=shutdown]').count(), 0, 'Bruno non amministra');
    log('Bruno entra dall\'invito');

    // Account: mail, niente chiavi a mano.
    await bruno.click('.home-user a[href="/profilo"]');
    await bruno.waitForURL(/\/profilo$/);
    await bruno.waitForSelector('#profilo .meta:has-text("Senza mail")');
    // La mail si cambia solo con la password dell'account (30 novembre 2026).
    const emailPw = '#profilo form:has(input[name=email]) input[name=password]';
    await bruno.fill('#profilo input[name=email]', 'Bruno@Esempio.it');
    await bruno.fill(emailPw, 'sbagliata');
    await bruno.click('#profilo button:text("Salva la mail")');
    await bruno.waitForSelector('#profilo [role=alert]:has-text("password")');
    await bruno.fill('#profilo input[name=email]', 'anna@esempio.it');
    await bruno.fill(emailPw, 'una baita in quota');
    await bruno.click('#profilo button:text("Salva la mail")');
    await bruno.waitForSelector('#profilo [role=alert]:has-text("già usata")');
    await bruno.fill('#profilo input[name=email]', 'Bruno@Esempio.it');
    await bruno.fill(emailPw, 'una baita in quota');
    await bruno.click('#profilo button:text("Salva la mail")');
    await bruno.waitForSelector('#profilo .meta:has-text("non ancora confermata")');
    assert.equal(await bruno.inputValue('#profilo input[name=email]'), 'bruno@esempio.it');
    log('mail aggiunta dal proprio account');
    assert.strictEqual(await bruno.locator('#profilo button:text("Crea una chiave")').count(), 0, 'niente chiavi a mano');
    await bruno.goBack(); await bruno.waitForSelector('.home-user');

    // Uscita e rientro.
    await bruno.click('.home-user form[action="/logout"] button');
    await bruno.waitForURL(/\/login/);
    await bruno.fill('input[name=username]', 'bruno'); await bruno.fill('input[name=password]', 'sbagliata'); await bruno.click('button[type=submit]');
    await bruno.waitForSelector('.auth-error');
    await bruno.fill('input[name=password]', 'una baita in quota'); await bruno.click('button[type=submit]');
    await bruno.waitForSelector('.home-user:has-text("bruno")');
    log('uscita e rientro');

    // Anna entra anche con la mail.
    await anna.click('.home-user form[action="/logout"] button');
    await anna.waitForURL(/\/login/);
    await anna.fill('input[name=username]', 'anna@esempio.it'); await anna.fill('input[name=password]', 'neve sul rifugio');
    await anna.click('button[type=submit]');
    await anna.waitForSelector('.home-user:has-text("Anna Rossi")');
    log('accesso con la mail');

    // La quota di sincronizzazione di Bruno, dal dialogo Utenti (3 dicembre 2026).
    await anna.click('[data-action=users]');
    const quota = '#users-dialog [data-quota=bruno]';
    await anna.waitForSelector(quota);
    assert.equal(await anna.inputValue(quota), '', 'vale quella del server');
    assert.equal(await anna.getAttribute(quota, 'placeholder'), '1024');
    await anna.fill(quota, '5'); await anna.press(quota, 'Tab');
    await anna.waitForSelector('#users-dialog li:has([data-quota=bruno]) .people-quota-usage:has-text("di 5.0 MB")');
    await anna.click('#users-dialog [aria-label=Chiudi]');
    await anna.click('[data-action=users]');
    await anna.waitForSelector(quota);
    assert.equal(await anna.inputValue(quota), '5', 'la quota resta');
    await anna.click('#users-dialog [aria-label=Chiudi]');
    log('quota scelta per Bruno');

    // Nessun segreto in chiaro nel database degli account.
    for (const f of fs.readdirSync(DATA).filter((n) => n.startsWith('system.db'))) {
      const t = fs.readFileSync(path.join(DATA, f), 'latin1');
      assert.ok(!t.includes('neve sul rifugio') && !t.includes('una baita in quota'), f);
    }
    assert.deepEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error(e);
    await anna.screenshot({ path: path.join(SP, 'utenti-anna.png') }).catch(() => {});
    await bruno.screenshot({ path: path.join(SP, 'utenti-bruno.png') }).catch(() => {});
    process.exitCode = 1;
  } finally {
    await browser.close(); srv.kill();
  }
})();
