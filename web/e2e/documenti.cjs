// Prova nel browser della condivisione di documenti (fase 10.8b): un server, Anna sull'app A,
// Bruno sull'app B. Anna condivide un capitolo dal menu ⋮ della sua riga; Bruno lo vede
// («documenti condivisi da anna»), lo scarica (solo quello), lo modifica e Anna riceve; Anna
// glielo toglie, e per Bruno non è più sul server.
// Uso: node web/e2e/documenti.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn, execFileSync } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const SERVER_BIN = path.join(path.dirname(BIN), `scrivistorie-server${path.extname(BIN)}`);
const D = (n) => path.join(SP, `documenti-${n}`);
const SHOTS = D('shots');
const SRV_PORT = 48071; const A_PORT = 48072; const B_PORT = 48073;
const SERVER = `http://localhost:${SRV_PORT}`;
const PW = 'neve sul rifugio'; const KPW = 'la frase lunga del portachiavi';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

function start(bin, args, env = {}) {
  const p = spawn(bin, args, { stdio: ['ignore', 'ignore', 'ignore'], env: { ...process.env, ...env } });
  return { p };
}

function invite(admin) {
  const out = execFileSync(SERVER_BIN, ['--data', D('server'), '--url', SERVER, 'utenti', 'invito', ...(admin ? ['--admin'] : [])]).toString();
  return out.match(/http\S+\/invito\/\w+/)[0];
}

(async () => {
  for (const n of ['server', 'a', 'b', 'conf-a', 'conf-b']) fs.rmSync(D(n), { recursive: true, force: true });
  fs.mkdirSync(SHOTS, { recursive: true });
  fs.mkdirSync(D('server'), { recursive: true });
  const invA = invite(true); const invB = invite(false);
  const srv = start(SERVER_BIN, ['--data', D('server'), '--bind', `127.0.0.1:${SRV_PORT}`, '--url', SERVER]);
  const appA = start(BIN, ['--data', D('a'), '--bind', `127.0.0.1:${A_PORT}`, '--token', 't', '--no-browser'], { XDG_CONFIG_HOME: D('conf-a'), SCRIVISTORIE_SENZA_PORTACHIAVI: '1' });
  const appB = start(BIN, ['--data', D('b'), '--bind', `127.0.0.1:${B_PORT}`, '--token', 't', '--no-browser'], { XDG_CONFIG_HOME: D('conf-b'), SCRIVISTORIE_SENZA_PORTACHIAVI: '1' });
  await sleep(1500);
  const browser = await chromium.launch();
  const ctxA = await browser.newContext({ viewport: { width: 1300, height: 900 } });
  const ctxB = await browser.newContext({ viewport: { width: 1300, height: 900 } });
  const errs = [];
  const shot = (p, n) => p.screenshot({ path: path.join(SHOTS, `${n}.png`) });
  let A; let B;
  try {
    const register = async (ctx, inv, user, name) => {
      const s = await ctx.newPage();
      await s.goto(inv);
      await s.fill('input[name=username]', user); await s.fill('input[name=name]', name);
      await s.fill('input[name=password]', PW); await s.fill('input[name=password2]', PW);
      await s.click('button[type=submit]');
      await s.waitForURL((u) => !u.pathname.startsWith('/invito'));
      await s.close();
    };
    await register(ctxA, invA, 'anna', 'Anna');
    await register(ctxB, invB, 'bruno', 'Bruno');

    const openSync = async (p) => {
      if (await p.locator('#sync-dialog[open]').count()) await p.click('#sync-dialog [aria-label="Chiudi"]');
      await p.click('.menu-brand .menu-button');
      await p.click('[data-action="sync"]');
      await p.waitForSelector('#sync-dialog .sync-body > *');
    };
    const link = async (p, ctx, device) => {
      await openSync(p);
      await p.fill('#sync-dialog input[name=server]', SERVER);
      await p.fill('#sync-dialog input[name=dispositivo]', device);
      const [popup] = await Promise.all([ctx.waitForEvent('page'), p.click('#sync-dialog button[type=submit]')]);
      // Per ogni collegamento si entra di nuovo con la password.
      await popup.waitForURL(/\/login/);
      await popup.fill('input[name=login], input[name=username]', ctx === ctxA ? 'anna' : 'bruno');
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
    // «Sincronizza» la prima volta: si crea il portachiavi.
    const firstSync = async (p, name) => {
      await row(p, name).locator('button:text-is("Sincronizza")').click();
      await p.waitForSelector('#keyring-new-dialog[open]');
      await p.fill('#keyring-new-dialog input[name=password]', KPW);
      await p.fill('#keyring-new-dialog input[name=password2]', KPW);
      await p.click('#keyring-new-dialog button[type=submit]');
      await p.waitForSelector('#recovery-dialog[open]', { timeout: 30000 });
      await p.check('#recovery-dialog input[name=salvata]');
      await p.click('#recovery-dialog .dialog-buttons .btn-primary');
      await row(p, name).locator('[data-sync-status="ok"]').waitFor({ timeout: 20000 });
    };
    const newSpace = async (p, port, name) => {
      await p.goto(`http://127.0.0.1:${port}/?token=t`);
      await p.fill('#space-name', name); await p.click('.new-space button[type=submit]'); await p.waitForURL(/\/s\//);
      return p.url().split('/s/')[1];
    };

    const newChapter = async (p, space, title, text) => {
      const r = p.locator(`li.space[data-space-node="${space}"] .space-row`); await r.hover(); await r.locator('.add-child').click();
      await p.fill('#new-object-dialog input[name=title]', title); await p.click('#new-object-dialog button[type=submit]');
      await p.waitForSelector(`.tab.active .tab-title:text("${title}")`);
      await p.locator('.pane.active .cs-editor').click();
      await p.keyboard.type(text);
      await sleep(1200);
    };

    // Anna: uno spazio con due capitoli, sincronizzato.
    A = await ctxA.newPage(); A.on('pageerror', (e) => errs.push(`A: ${e.message}`));
    const saga = await newSpace(A, A_PORT, 'La saga del passo');
    await newChapter(A, saga, 'Il valico', 'Il vento fischiava sul valico.');
    await newChapter(A, saga, 'Il segreto', 'Nessuno doveva saperlo.');
    await link(A, ctxA, 'Computer di Anna');
    await firstSync(A, 'La saga del passo');

    // Bruno: collegato, con un portachiavi suo.
    B = await ctxB.newPage(); B.on('pageerror', (e) => errs.push(`B: ${e.message}`));
    const appunti = await newSpace(B, B_PORT, 'Appunti di Bruno');
    await link(B, ctxB, 'Computer di Bruno');
    await firstSync(B, 'Appunti di Bruno');

    // Anna condivide «Il valico» dal menu ⋮ del capitolo.
    if (await A.locator('#sync-dialog[open]').count()) await A.click('#sync-dialog [aria-label="Chiudi"]');
    const chRow = A.locator(`li.space[data-space-node="${saga}"] .tree .row`, { hasText: 'Il valico' }).first();
    await chRow.hover();
    await chRow.locator('[data-row-menu]').click();
    await A.click('.row-popup button:text-is("Condividi…")');
    await A.waitForSelector('#share-dialog .share-people p.meta:has-text("non è condiviso")');
    await shot(A, '1-condividi-documento');
    await A.fill('#share-dialog input[name=nome]', 'bruno');
    await A.selectOption('#share-dialog .share-form select[name=ruolo]', 'editor');
    await A.click('#share-dialog button[type=submit]');
    // Fatto: il dialogo si chiude e un avviso lo dice, con l'impronta (1 dicembre 2026).
    await A.waitForSelector('.toast:has-text("Condiviso con bruno"):has-text("Impronta")', { timeout: 30000 });
    await A.waitForSelector('#share-dialog', { state: 'detached' });
    await chRow.hover();
    await chRow.locator('[data-row-menu]').click();
    await A.click('.row-popup button:text-is("Condividi…")');
    const li = A.locator('#share-dialog .share-list li[data-person="bruno"]');
    await li.waitFor();
    assert.match((await li.locator('.share-fingerprint').textContent()).trim(), /^([0-9A-Z]{4}-){9}[0-9A-Z]{4}$/);
    await shot(A, '2-documento-condiviso');
    await A.click('#share-dialog [aria-label="Chiudi"]');
    // Nei dettagli del capitolo: «Condiviso con» Bruno; non in quelli dell'altro.
    await A.locator(`li.space[data-space-node="${saga}"] .tree .row .title:text-is("Il valico")`).click();
    const sharedA = A.locator('#details .shared-with:not([hidden])');
    await sharedA.locator('li:has-text("Bruno")').waitFor({ timeout: 10000 });
    assert.ok((await sharedA.textContent()).includes('può modificare · questo documento'), await sharedA.textContent());
    await shot(A, '2b-condiviso-con');
    await A.locator(`li.space[data-space-node="${saga}"] .tree .row .title:text-is("Il segreto")`).click();
    await A.waitForSelector('#details .details-head h2:text("Il segreto")');
    await sleep(800);
    assert.strictEqual(await A.locator('#details .shared-with:not([hidden])').count(), 0, 'l\'altro capitolo non è condiviso');

    // Bruno: «Il valico», documenti condivisi da anna; lo scarica.
    await openSync(B);
    const remote = B.locator(`#sync-dialog .sync-space[data-sync-space="${saga}"]`);
    await remote.waitFor({ timeout: 15000 });
    const text = (await remote.textContent()).replace(/\s+/g, ' ');
    log('Bruno vede:', text);
    assert.ok(text.includes('Il valico') && text.includes('documenti condivisi da anna'), text);
    await remote.locator('button:text-is("Scarica")').click();
    await B.waitForSelector('.toast:has-text("è su questo computer")', { timeout: 20000 });
    await openSync(B);
    await row(B, 'Il valico').locator('[data-sync-status="ok"]').waitFor({ timeout: 20000 });
    await shot(B, '3-bruno-scaricato');
    await B.goto(`http://127.0.0.1:${B_PORT}/s/${saga}`);
    const tree = B.locator(`li.space[data-space-node="${saga}"] .tree .row .title:text-is("Il valico")`);
    await tree.waitFor({ timeout: 10000 });
    assert.strictEqual(await B.locator(`li.space[data-space-node="${saga}"] .tree .row .title:text-is("Il segreto")`).count(), 0, 'il resto non arriva');
    await tree.click();
    await B.waitForSelector('.pane.active .cs-editor:has-text("fischiava")');
    const sharedB = B.locator('#details .shared-with:not([hidden])');
    await sharedB.locator('li:has-text("Proprietario")').waitFor({ timeout: 10000 });
    assert.ok((await sharedB.textContent()).includes('tu'), await sharedB.textContent());
    // Senza «può esportare, copiare e duplicare»: copia dall'editor fermata, niente «Duplica».
    assert.ok(await B.locator(`li.space[data-space-node="${saga}"][data-no-export]`).count(), 'lo spazio senza esportazione');
    await B.locator('.pane.active .cs-editor').click();
    await B.keyboard.press('Control+a');
    await B.keyboard.press('Control+c');
    await B.waitForSelector('.toast:has-text("non permette di copiare")', { timeout: 5000 });
    const rB = B.locator(`li.space[data-space-node="${saga}"] .tree .row`, { hasText: 'Il valico' }).first();
    await rB.hover();
    await rB.locator('.row-menu').click();
    const items = await B.locator('.row-popup button').allTextContents();
    assert.ok(!items.includes('Duplica') && !items.includes('Copia'), items.join(' | '));
    await shot(B, '3b-senza-esportazione');
    await B.keyboard.press('Escape');
    log('Bruno: copia e duplica bloccate');
    // Bruno scrive; Anna riceve.
    await B.locator('.pane.active .cs-editor').click();
    await B.keyboard.press('End');
    await B.keyboard.type(' Bruno era d’accordo.');
    await sleep(1500);
    await openSync(B);
    await B.click('#sync-dialog button:text-is("Sincronizza ora")');
    await row(B, 'Il valico').locator('[data-sync-status="ok"]').waitFor({ timeout: 20000 });
    await openSync(A);
    await A.click('#sync-dialog button:text-is("Sincronizza ora")');
    await row(A, 'La saga del passo').locator('[data-sync-status="ok"]').waitFor({ timeout: 20000 });
    await A.click('#sync-dialog [aria-label="Chiudi"]');
    await A.locator(`li.space[data-space-node="${saga}"] .tree .row .title:text-is("Il valico")`).click();
    await A.waitForSelector('.pane.active .cs-editor:has-text("Bruno era d’accordo")', { timeout: 10000 });
    log('Anna riceve ciò che ha scritto Bruno');

    // «Può condividere»: Anna lo dà a Bruno; Bruno, dal menu ⋮, chiede di condividere (lo fa
    // l'app di Anna). Una persona che non c'è: l'errore nel dialogo.
    await chRow.hover();
    await chRow.locator('[data-row-menu]').click();
    await A.click('.row-popup button:text-is("Condividi…")');
    const perm = A.locator('#share-dialog li[data-person="bruno"] [data-perm="condivide"] input');
    await perm.waitFor();
    await perm.check();
    await sleep(1500);
    await A.click('#share-dialog [aria-label="Chiudi"]');
    await openSync(B);
    await B.click('#sync-dialog button:text-is("Sincronizza ora")');
    await row(B, 'Il valico').locator('[data-sync-status="ok"]').waitFor({ timeout: 20000 });
    await B.click('#sync-dialog [aria-label="Chiudi"]');
    await B.waitForSelector(`li.space[data-space-node="${saga}"][data-can-share]`, { timeout: 15000 });
    const rB2 = B.locator(`li.space[data-space-node="${saga}"] .tree .row`, { hasText: 'Il valico' }).first();
    await rB2.hover();
    await rB2.locator('.row-menu').click();
    await B.click('.row-popup button:text-is("Condividi…")');
    await B.waitForSelector('#share-dialog p.meta:has-text("prossimo giro")');
    assert.ok(await B.locator('#share-dialog .share-requests:has-text("Nessuna richiesta")').count(), 'nessuna richiesta');
    await B.fill('#share-dialog input[name=nome]', 'nessuno');
    await B.click('#share-dialog button[type=submit]');
    await B.waitForSelector('#share-dialog .dialog-error:not(:empty)', { timeout: 15000 });
    await shot(B, '3c-chiedi-di-condividere');
    await B.click('#share-dialog [aria-label="Chiudi"]');
    log('Bruno: può chiedere di condividere');

    // Anna toglie il documento a Bruno.
    await chRow.hover();
    await chRow.locator('[data-row-menu]').click();
    await A.click('.row-popup button:text-is("Condividi…")');
    await A.waitForSelector('#share-dialog li[data-person="bruno"]');
    await A.locator('#share-dialog li[data-person="bruno"] button:text-is("Togli")').click();
    await A.click('.confirm-dialog button[value="yes"]');
    await A.waitForSelector('#share-dialog .share-people p.meta:has-text("non è condiviso")', { timeout: 30000 });
    await shot(A, '4-tolto');
    // Bruno ha il documento aperto: senza fare niente, un riquadro gli dice che l'accesso è
    // stato tolto, la scheda si chiude e la copia qui non c'è più.
    const avviso = B.locator('dialog.access-revoked[open]');
    await avviso.waitFor({ timeout: 30000 });
    const testo = await avviso.textContent();
    assert.ok(testo.includes('Anna') && testo.includes('Il valico') && testo.includes('eliminata'), testo);
    await shot(B, '5-accesso-tolto');
    await avviso.locator('button').click();
    await B.waitForSelector('.pane .cs-editor:has-text("Bruno era d’accordo")', { state: 'detached', timeout: 10000 });
    await B.waitForSelector(`li.space[data-space-node="${saga}"]`, { state: 'detached', timeout: 10000 });
    await B.waitForSelector('#sync-dialog .sync-space:has-text("Il valico")', { state: 'detached', timeout: 10000 });
    log('Bruno: avvisato, scheda chiusa, copia eliminata');

    // Anna cede «Il segreto» a Bruno (dopo averglielo condiviso) e resta editor; Bruno lo porta
    // in «Appunti di Bruno». Al giro di Anna esce dal suo spazio e le torna condiviso da Bruno.
    if (await A.locator('#share-dialog[open]').count()) await A.click('#share-dialog [aria-label="Chiudi"]');
    const segreto = A.locator(`li.space[data-space-node="${saga}"] .tree .row`, { hasText: 'Il segreto' }).first();
    await segreto.hover();
    await segreto.locator('[data-row-menu]').click();
    await A.click('.row-popup button:text-is("Condividi…")');
    await A.fill('#share-dialog input[name=nome]', 'bruno');
    await A.selectOption('#share-dialog .share-form select[name=ruolo]', 'lettore');
    await A.click('#share-dialog button[type=submit]');
    await A.waitForSelector('.toast:has-text("Condiviso con bruno")', { timeout: 30000 });
    await A.waitForSelector('#share-dialog', { state: 'detached' });
    await segreto.hover();
    await segreto.locator('[data-row-menu]').click();
    await A.click('.row-popup button:text-is("Condividi…")');
    await A.locator('#share-dialog li[data-person="bruno"] [data-give]').click({ timeout: 30000 });
    await A.click('.choice-dialog button[value="editor"]');
    await A.waitForSelector('.toast:has-text("Hai offerto «Il segreto»")', { timeout: 30000 });
    await segreto.hover();
    await segreto.locator('[data-row-menu]').click();
    await A.click('.row-popup button:text-is("Condividi…")');
    await A.waitForSelector('#share-dialog .share-handover:has-text("In attesa che bruno")', { timeout: 30000 });
    await shot(A, '6-cedi-documento');
    await A.click('#share-dialog [aria-label="Chiudi"]');
    // Bruno: al suo giro, il riquadro del documento ceduto; lo prende dal dialogo.
    await openSync(B);
    await B.click('#sync-dialog button:text-is("Sincronizza ora")');
    await B.locator('#sync-offers [data-offer^="documento:"]').waitFor({ timeout: 30000 });
    await openSync(B);
    const offerta = B.locator('#sync-dialog [data-doc-offer]');
    await offerta.waitFor({ timeout: 20000 });
    assert.ok((await offerta.textContent()).includes('anna ti cede'), await offerta.textContent());
    await offerta.locator('select[name=spazio]').selectOption(appunti);
    await shot(B, '7-offerta-documento');
    await offerta.locator('button:text-is("Prendi il documento")').click();
    await offerta.waitFor({ state: 'detached', timeout: 60000 });
    await B.waitForSelector('.toast:has-text("ora è tuo")', { timeout: 10000 });
    await B.locator('#sync-offers [data-offer^="documento:"]').waitFor({ state: 'detached', timeout: 10000 });
    await B.goto(`http://127.0.0.1:${B_PORT}/s/${appunti}`);
    await B.waitForSelector(`li.space[data-space-node="${appunti}"] .tree .row .title:text-is("Il segreto")`, { timeout: 15000 });
    log('Bruno: «Il segreto» è nel suo spazio');
    await openSync(A);
    await A.click('#sync-dialog button:text-is("Sincronizza ora")');
    await row(A, 'La saga del passo').locator('[data-sync-status="ok"]').waitFor({ timeout: 20000 });
    await A.click('#sync-dialog button:text-is("Sincronizza ora")');
    await A.waitForSelector(`li.space[data-space-node="${saga}"] .tree .row .title:text-is("Il segreto")`, { state: 'detached', timeout: 20000 });
    await A.waitForSelector(`li.space[data-space-node="${appunti}"]`, { timeout: 30000 });
    // Nessun avviso di sicurezza (togliere una condivisione non è una manomissione).
    assert.strictEqual(await row(A, 'La saga del passo').locator('.sync-alarms').count(), 0, 'nessun allarme');
    await shot(A, '8-documento-ceduto');
    log('Anna: il documento è uscito dal suo spazio e le torna da Bruno');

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
