// Prova nel browser dell'iscrizione al server (fase 10.2), con le mail scritte in una cartella:
// - l'amministratore sceglie la modalità in Utenti… (invito, libera, con approvazione);
// - con l'approvazione: iscrizione, mail di conferma, conferma con il pulsante, attesa, mail
//   agli amministratori, Approva, mail «attivo», accesso;
// - password dimenticata con il link per mail;
// - iscrizione libera: dopo la conferma si entra subito; una mail già usata riceve
//   «hai già un account» e la pagina risponde come sempre;
// - invito mandato per mail;
// - profilo (fase 10.3): sessioni, «Scarica i miei dati», eliminazione dell'account con
//   annullamento (dal login) ed «Elimina subito» dell'amministratrice.
// Uso: node web/e2e/iscrizione.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const SERVER_BIN = path.join(path.dirname(BIN), `scrivistorie-server${path.extname(BIN)}`);
const DIR = path.join(SP, 'iscrizione'); const DATA = path.join(DIR, 'dati'); const POSTA = path.join(DIR, 'posta');
const PORT = 47982; const BASE = `http://127.0.0.1:${PORT}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

/** L'ultima mail per `to` (aspetta che arrivi). */
async function mailTo(to, subject) {
  for (let i = 0; i < 40; i++) {
    const files = fs.existsSync(POSTA) ? fs.readdirSync(POSTA).sort().reverse() : [];
    for (const f of files) {
      const t = fs.readFileSync(path.join(POSTA, f), 'utf8');
      if (t.includes(`A: ${to}`) && (!subject || t.includes(`Oggetto: ${subject}`))) return t;
    }
    await sleep(250);
  }
  throw new Error(`nessuna mail per ${to} (${subject || ''})`);
}
const linkIn = (text, kind) => text.match(new RegExp(`http\\S+/${kind}/\\w+`))[0];

async function register(page, { email, username, password }) {
  await page.goto(`${BASE}/login`);
  await page.click('a:text("Iscriviti")');
  await page.waitForURL(/\/iscrizione/);
  await page.fill('input[name=email]', email);
  await page.fill('input[name=username]', username);
  await page.fill('input[name=password]', password);
  await page.fill('input[name=password2]', password);
  assert.ok(await page.isVisible('label:has-text("approvo specificamente le clausole relative a: Modifica unilaterale del servizio, Limitazione di responsabilità, Sospensione account, Deroga al foro competente.")'));
  for (const n of ['accetto', 'clausole', 'mail_servizio']) await page.check(`input[name=${n}]`);
  if (process.env.SHOT && username === 'carla') await page.screenshot({ path: path.join(SP, 'iscrizione-modulo.png'), fullPage: true });
  await sleep(2100); // chi invia in meno di 2 secondi è un programma
  // La verifica automatica (captcha.js): fatta in background mentre si scrive.
  await page.waitForSelector('form .captcha.ok', { timeout: 15000 });
  assert.strictEqual((await page.textContent('form .captcha')).trim(), '✓ Verifica automatica fatta');
  if (!register.logged) {
    register.logged = true;
    log(`verifica automatica dell'iscrizione in ${await page.getAttribute('form .captcha', 'data-ms')} ms`);
  }
  await page.click('button[type=submit]');
  await page.waitForSelector('h2:text("Controlla la posta")');
}

(async () => {
  fs.rmSync(DIR, { recursive: true, force: true });
  fs.mkdirSync(DIR, { recursive: true });
  fs.writeFileSync(path.join(DIR, 'server.toml'), `data = "dati"\nbind = "127.0.0.1:${PORT}"\nurl = "${BASE}"\n\n[mail]\nmittente = "Scrivistorie <noreply@esempio.it>"\ncartella = "posta"\n`);
  // I testi da accettare li serve il server, dalla cartella dei dati.
  fs.mkdirSync(path.join(DATA, 'pagine'), { recursive: true });
  fs.writeFileSync(path.join(DATA, 'pagine', 'termini.md'), '# Termini e Condizioni d\'Uso\n\nProva.\n');
  const out = [];
  const srv = spawn(SERVER_BIN, ['--config', path.join(DIR, 'server.toml')], { stdio: ['ignore', 'pipe', 'pipe'] });
  srv.stdout.on('data', (d) => out.push(String(d))); srv.stderr.on('data', () => {});
  await sleep(1500);
  const browser = await chromium.launch();
  const ctx = () => browser.newContext({ viewport: { width: 1300, height: 900 } });
  const anna = await (await ctx()).newPage();
  const carla = await (await ctx()).newPage();
  const errs = []; for (const p of [anna, carla]) p.on('pageerror', (e) => errs.push(e.message));
  try {
    assert.ok(out.join('').includes('prova: non partono'), 'mail nella cartella');
    // Il primo amministratore, con la mail.
    await anna.goto(out.join('').match(/http\S+\/invito\/\w+/)[0]);
    await anna.fill('input[name=username]', 'anna'); await anna.fill('input[name=email]', 'anna@esempio.it');
    await anna.fill('input[name=password]', 'neve sul rifugio'); await anna.fill('input[name=password2]', 'neve sul rifugio');
    await anna.click('button[type=submit]');
    await anna.waitForSelector('.home-user');

    // Solo su invito: niente «Iscriviti».
    await carla.goto(`${BASE}/login`);
    assert.ok(!(await carla.isVisible('a:text("Iscriviti")')));
    assert.ok(await carla.isVisible('a:text("Password dimenticata?")'));

    // L'amministratore sceglie l'iscrizione con approvazione.
    await anna.click('[data-action=users]');
    await anna.waitForSelector('#users-dialog input[name=iscrizioni][value=invito]:checked');
    await anna.check('#users-dialog input[name=iscrizioni][value=approvazione]');
    await sleep(300);
    await anna.click('#users-dialog [aria-label=Chiudi]');
    log('modalità scelta: con approvazione');

    // Carla si iscrive.
    await register(carla, { email: 'Carla@Esempio.it', username: 'carla', password: 'una baita in quota' });
    let m = await mailTo('carla@esempio.it', 'Conferma la tua iscrizione a Scrivistorie');
    assert.ok(m.includes('un amministratore approverà'));
    await carla.goto(linkIn(m, 'conferma'));
    await carla.click('button:text("Conferma la mail")');
    await carla.waitForSelector('text=un amministratore deve approvare');
    await carla.goto(`${BASE}/login`);
    await carla.fill('input[name=username]', 'carla'); await carla.fill('input[name=password]', 'una baita in quota');
    await carla.click('button[type=submit]');
    await carla.waitForSelector('.auth-error:has-text("approvazione")');
    m = await mailTo('anna@esempio.it', 'Un\'iscrizione da approvare su Scrivistorie');
    assert.ok(m.includes('«carla»'));
    log('iscrizione confermata, in attesa; l\'amministratrice è avvisata');

    // Approvazione.
    await anna.click('[data-action=users]');
    await anna.waitForSelector('#users-dialog [data-approva=carla]');
    if (process.env.SHOT) await anna.screenshot({ path: path.join(SP, 'iscrizione-utenti.png') });
    await anna.click('#users-dialog [data-approva=carla]');
    await anna.waitForSelector('#users-dialog [data-approva=carla]', { state: 'detached' });
    await anna.click('#users-dialog [aria-label=Chiudi]');
    await mailTo('carla@esempio.it', 'Il tuo account Scrivistorie è attivo');
    await carla.fill('input[name=password]', 'una baita in quota');
    await carla.click('button[type=submit]');
    await carla.waitForSelector('.home-user');
    log('approvata: Carla entra');

    // Consensi: registrati uno per uno; le comunicazioni commerciali si danno dall'account.
    await carla.click('.home-user a:text("Account")');
    await carla.waitForURL(/\/profilo$/);
    await carla.waitForSelector('#profilo .consent-list li:has-text("Clausole approvate")');
    assert.equal(await carla.isChecked('#profilo input[name=mail_commerciali]'), false);
    await carla.check('#profilo input[name=mail_commerciali]');
    await carla.waitForSelector('#profilo .consent-list li:has-text("Comunicazioni commerciali: dato")');
    if (process.env.SHOT) await carla.screenshot({ path: path.join(SP, 'account-consensi.png') });
    const acc = await carla.evaluate(async () => (await fetch('/api/account')).json());
    assert.deepEqual(acc.consensi.map((c) => c.tipo), ['termini', 'privacy', 'clausole', 'mail_servizio', 'mail_commerciali', 'mail_commerciali']);
    assert.equal(acc.mail_commerciali, true);
    assert.match(acc.consensi[0].versione, /^\/pagina\/termini\?v=\w{12}$/);
    assert.equal(acc.consensi[1].versione, '/pagina/privacy (non pubblicato)');
    const t = await carla.evaluate(async () => (await fetch('/pagina/termini')).text());
    assert.ok(t.includes('<h1>Termini e Condizioni d’Uso</h1>') || t.includes("<h1>Termini e Condizioni d'Uso</h1>") || t.includes('<h1>Termini e Condizioni d&#39;Uso</h1>'), t.slice(0, 300));
    await carla.goto(`${BASE}/`);
    log('consensi separati; le comunicazioni commerciali si cambiano dall\'account');

    // Password dimenticata.
    const ospite = await (await ctx()).newPage();
    await ospite.goto(`${BASE}/login`);
    await ospite.click('a:text("Password dimenticata?")');
    await ospite.fill('input[name=login]', 'carla@esempio.it');
    await ospite.click('button[type=submit]');
    await ospite.waitForSelector('text=ti abbiamo mandato un link');
    m = await mailTo('carla@esempio.it', 'Password nuova per Scrivistorie');
    await ospite.goto(linkIn(m, 'invito'));
    await ospite.fill('input[name=password]', 'un rifugio sotto la neve'); await ospite.fill('input[name=password2]', 'un rifugio sotto la neve');
    await ospite.click('button[type=submit]');
    await ospite.waitForSelector('.home-user');
    await sleep(500);
    assert.ok(!fs.readdirSync(POSTA).some((f) => {
      const t = fs.readFileSync(path.join(POSTA, f), 'utf8');
      return t.includes('A: carla@esempio.it') && t.includes('Oggetto: Benvenuto');
    }), 'una password nuova non manda il benvenuto');
    log('password dimenticata: link per mail');

    // Iscrizione libera: si entra subito dopo la conferma.
    await anna.click('[data-action=users]');
    await anna.check('#users-dialog input[name=iscrizioni][value=libera]');
    await sleep(300);
    await anna.click('#users-dialog [aria-label=Chiudi]');
    const dario = await (await ctx()).newPage();
    await register(dario, { email: 'dario@esempio.it', username: 'dario', password: 'il fuoco era spento' });
    m = await mailTo('dario@esempio.it', 'Conferma la tua iscrizione a Scrivistorie');
    await dario.goto(linkIn(m, 'conferma'));
    await dario.click('button:text("Conferma la mail")');
    await dario.waitForSelector('.home-user');
    m = await mailTo('dario@esempio.it', 'Benvenuto su Scrivistorie: come cominciare');
    assert.ok(m.includes(`indirizzo di questo server, ${BASE}`) && m.includes('?token=') && m.includes('Sincronizzazione'), m);
    log('iscrizione libera: Dario entra dopo la conferma, e riceve i primi passi');

    // La mail di Carla di nuovo: la pagina non lo dice, la mail sì.
    const terzo = await (await ctx()).newPage();
    await register(terzo, { email: 'carla@esempio.it', username: 'carla2', password: 'una baita in quota' });
    await mailTo('carla@esempio.it', 'Hai già un account su Scrivistorie');
    log('mail già usata: stessa pagina, mail «hai già un account»');

    // Invito per mail.
    await anna.click('[data-action=users]');
    await anna.fill('#users-dialog input[name=invito-mail]', 'eva@esempio.it');
    await anna.click('#users-dialog button:text("Crea un invito")');
    await anna.waitForSelector('#users-dialog :text("mandato a eva@esempio.it")');
    m = await mailTo('eva@esempio.it', 'Un invito su Scrivistorie');
    assert.ok(/\/invito\/\w+/.test(m));
    log('invito mandato per mail');
    await anna.click('#users-dialog [aria-label=Chiudi]');
    const eva = await (await ctx()).newPage();
    await eva.goto(linkIn(m, 'invito'));
    await eva.fill('input[name=username]', 'eva');
    if (!(await eva.inputValue('input[name=email]'))) await eva.fill('input[name=email]', 'eva@esempio.it');
    await eva.fill('input[name=password]', 'la luna sopra il bosco'); await eva.fill('input[name=password2]', 'la luna sopra il bosco');
    await eva.click('button[type=submit]');
    await eva.waitForSelector('.home-user');
    m = await mailTo('eva@esempio.it', 'Benvenuto su Scrivistorie: come cominciare');
    assert.ok(m.includes('«eva»') && m.includes('?token='), m);
    log('invito accettato: la mail con i primi passi');

    // Profilo (fase 10.3). Dario ha due sessioni.
    const dario2 = await (await ctx()).newPage();
    await dario2.goto(`${BASE}/login`);
    await dario2.fill('input[name=username]', 'dario'); await dario2.fill('input[name=password]', 'il fuoco era spento');
    await dario2.click('button[type=submit]'); await dario2.waitForSelector('.home-user');
    await dario.goto(`${BASE}/profilo`);
    await dario.waitForSelector('#profilo .session-list li >> nth=1');
    assert.equal(await dario.locator('#profilo .session-list .session-current').count(), 1);
    await dario.click('#profilo button:text("Esci da tutti gli altri dispositivi")');
    await dario.waitForFunction(() => document.querySelectorAll('#profilo .session-list li').length === 1);
    await dario2.goto(`${BASE}/`); await dario2.waitForURL(/\/login/);
    log('profilo: sessioni aperte, «esci da tutti gli altri dispositivi»');
    const [download] = await Promise.all([dario.waitForEvent('download'), dario.click('#profilo a:text("Scarica i miei dati")')]);
    assert.match(download.suggestedFilename(), /^scrivistorie-dario-\d{4}-\d\d-\d\d\.zip$/);
    const zip = fs.readFileSync(await download.path());
    for (const name of ['LEGGIMI.txt', 'account.json']) {
      assert.ok(zip.includes(Buffer.from(name)), `nello zip: ${name}`);
    }
    log('«Scarica i miei dati»: zip con l\'account');

    // Eliminazione: riepilogo, password e nome utente.
    await dario.click('#profilo button:text("Elimina l\'account…")');
    await dario.waitForSelector('#profilo .danger-list li:has-text("Non hai spazi tuoi")');
    if (process.env.SHOT) await dario.screenshot({ path: path.join(SP, 'profilo-elimina.png'), fullPage: true });
    await dario.fill('#profilo input[name=elimina-password]', 'il fuoco era spento');
    await dario.fill('#profilo input[name=elimina-utente]', 'dari');
    await dario.click('#profilo button:text("Elimina il mio account")');
    await dario.waitForSelector('#profilo [role=alert]:has-text("nome utente")');
    await dario.fill('#profilo input[name=elimina-utente]', 'dario');
    await dario.click('#profilo button:text("Elimina il mio account")');
    await dario.waitForSelector('#profilo h2:text("Account in eliminazione")');
    m = await mailTo('dario@esempio.it', 'Il tuo account Scrivistorie sarà eliminato');
    assert.ok(/\/annulla-eliminazione\/\w+/.test(m));
    // Entrando con la password si può annullare.
    await dario.goto(`${BASE}/login`);
    await dario.fill('input[name=username]', 'dario'); await dario.fill('input[name=password]', 'il fuoco era spento');
    await dario.click('button[type=submit]');
    await dario.waitForSelector('h2:text("Account in eliminazione")');
    await dario.click('button:text("Annulla l\'eliminazione")');
    await dario.waitForURL(/\/profilo$/);
    log('eliminazione chiesta (mail) e annullata entrando');

    // Di nuovo; l'amministratrice lo elimina subito.
    const r = await dario.evaluate(async () => (await fetch('/api/account/elimina', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ password: 'il fuoco era spento', username: 'dario' }) })).status);
    assert.equal(r, 200);
    await anna.click('[data-action=users]');
    await anna.waitForSelector('#users-dialog [data-elimina=dario]');
    if (process.env.SHOT) await anna.screenshot({ path: path.join(SP, 'utenti-eliminazione.png') });
    anna.once('dialog', (d) => d.accept());
    await anna.click('#users-dialog [data-elimina=dario]');
    await anna.waitForSelector('#users-dialog [data-elimina=dario]', { state: 'detached' });
    await mailTo('dario@esempio.it', 'Il tuo account Scrivistorie è stato eliminato');
    log('«Elimina subito»: account tolto, mail «eliminato»');

    // L'amministratrice elimina un account attivo con tutti i suoi dati: Carla ricomincia da
    // capo, con lo stesso nome utente e la stessa mail.
    const conferme = () => (fs.existsSync(POSTA) ? fs.readdirSync(POSTA) : [])
      .filter((f) => { const t = fs.readFileSync(path.join(POSTA, f), 'utf8'); return t.includes('A: carla@esempio.it') && t.includes('Oggetto: Conferma la tua iscrizione'); }).length;
    const prima = conferme();
    await anna.waitForSelector('#users-dialog [data-elimina-account=carla]');
    assert.ok(!(await anna.isVisible('#users-dialog [data-elimina-account=anna]')), 'il proprio account no');
    if (process.env.SHOT) await anna.screenshot({ path: path.join(SP, 'utenti-elimina-account.png') });
    anna.once('dialog', (d) => d.accept());
    await anna.click('#users-dialog [data-elimina-account=carla]');
    await anna.waitForSelector('#users-dialog [data-elimina-account=carla]', { state: 'detached' });
    await anna.waitForSelector('#users-dialog [role=status]:has-text("carla")');
    await register(carla, { email: 'carla@esempio.it', username: 'carla', password: 'una baita in quota' });
    for (let i = 0; i < 40 && conferme() === prima; i++) await sleep(250);
    assert.strictEqual(conferme(), prima + 1, 'la mail di conferma della nuova iscrizione');
    log('«Elimina…»: account attivo tolto con i suoi dati; stessa mail e nome utente di nuovo liberi');

    assert.deepEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error(e, errs);
    await anna.screenshot({ path: path.join(SP, 'iscrizione-anna.png') }).catch(() => {});
    await carla.screenshot({ path: path.join(SP, 'iscrizione-carla.png') }).catch(() => {});
    process.exitCode = 1;
  } finally {
    await browser.close(); srv.kill();
  }
})();
