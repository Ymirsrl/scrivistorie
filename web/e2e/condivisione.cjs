// Prova nel browser della condivisione cifrata (fase 10.8): un server, Anna sull'app A, Bruno
// sull'app B. Anna sincronizza uno spazio e lo condivide con Bruno (la chiave di Bruno si
// ricorda al primo uso, con l'impronta); Bruno lo vede «condiviso da anna» e lo scarica; Anna
// lo toglie, e per Bruno lo spazio non è più sul server (la sua copia resta).
// Uso: node web/e2e/condivisione.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn, execFileSync } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const SERVER_BIN = path.join(path.dirname(BIN), `scrivistorie-server${path.extname(BIN)}`);
const D = (n) => path.join(SP, `condivisione-${n}`);
const SHOTS = D('shots');
const SRV_PORT = 48061; const A_PORT = 48062; const B_PORT = 48063;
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

    // Anna: uno spazio con un capitolo, sincronizzato.
    A = await ctxA.newPage(); A.on('pageerror', (e) => errs.push(`A: ${e.message}`));
    const romanzo = await newSpace(A, A_PORT, 'Romanzo a quattro mani');
    const r = A.locator(`li.space[data-space-node="${romanzo}"] .space-row`); await r.hover(); await r.locator('.add-child').click();
    await A.fill('#new-object-dialog input[name=title]', 'Il rifugio'); await A.click('#new-object-dialog button[type=submit]');
    await A.waitForSelector('.tab.active .tab-title:text("Il rifugio")');
    await A.locator('.pane.active .cs-editor').click();
    await A.keyboard.type('La stufa era accesa e fuori nevicava.');
    await sleep(1200);
    await link(A, ctxA, 'Computer di Anna');
    await firstSync(A, 'Romanzo a quattro mani');

    // Bruno: collegato, con un portachiavi suo (nasce sincronizzando uno spazio suo).
    B = await ctxB.newPage(); B.on('pageerror', (e) => errs.push(`B: ${e.message}`));
    await newSpace(B, B_PORT, 'Appunti di Bruno');
    await link(B, ctxB, 'Computer di Bruno');
    await firstSync(B, 'Appunti di Bruno');
    assert.strictEqual(await row(B, 'Romanzo').count(), 0, 'Bruno non lo vede ancora');

    // Anna condivide con Bruno.
    await row(A, 'Romanzo').locator('button:text-is("Condividi…")').click();
    await A.waitForSelector('#share-dialog .share-list li[data-person="anna"]');
    await shot(A, '1-condividi');
    await A.fill('#share-dialog input[name=nome]', 'carla');
    await A.click('#share-dialog button[type=submit]');
    await A.waitForSelector('#share-dialog .dialog-error:not([hidden]):has-text("carla")');
    await A.fill('#share-dialog input[name=nome]', 'bruno');
    await A.selectOption('#share-dialog .share-form select[name=ruolo]', 'editor');
    await A.click('#share-dialog button[type=submit]');
    // Fatto: il dialogo si chiude e un avviso dice con chi, con l'impronta (1 dicembre 2026).
    await A.waitForSelector('.toast:has-text("Condiviso con bruno"):has-text("Impronta")', { timeout: 20000 });
    await A.waitForSelector('#share-dialog', { state: 'detached' });
    await A.waitForSelector('#sync-dialog', { state: 'detached' });
    await openSync(A);
    await row(A, 'Romanzo').locator('button:text-is("Condividi…")').click();
    const li = A.locator('#share-dialog .share-list li[data-person="bruno"]');
    await li.waitFor();
    assert.strictEqual(await li.getAttribute('data-check'), 'ok');
    const fp = (await li.locator('.share-fingerprint').textContent()).trim();
    assert.match(fp, /^([0-9A-Z]{4}-){9}[0-9A-Z]{4}$/, fp);
    log('impronta di Bruno:', fp);
    await shot(A, '2-condiviso');
    await A.click('#share-dialog [aria-label="Chiudi"]');

    // Bruno: lo spazio arriva, «condiviso da anna»; al suo giro un riquadro glielo propone, e
    // lo scarica da lì.
    await openSync(B);
    const remote = B.locator(`#sync-dialog .sync-space[data-sync-space="${romanzo}"]`);
    await remote.waitFor({ timeout: 15000 });
    const text = (await remote.textContent()).replace(/\s+/g, ' ');
    log('Bruno vede:', text);
    assert.ok(text.includes('Romanzo a quattro mani') && text.includes('condiviso da anna'), text);
    await shot(B, '3-bruno-vede');
    await B.click('#sync-dialog button:text-is("Sincronizza ora")');
    await B.click('#sync-dialog [aria-label="Chiudi"]');
    const card = B.locator(`#sync-offers [data-offer="spazio:${romanzo}"]`);
    await card.waitFor({ timeout: 30000 });
    const cardText = await card.textContent();
    assert.ok(cardText.includes('anna') && cardText.includes('Romanzo a quattro mani'), cardText);
    await shot(B, '3b-bruno-offerta');
    await card.locator('button:text-is("Scarica")').click();
    await B.waitForSelector('.toast:has-text("è su questo computer")', { timeout: 20000 });
    await card.waitFor({ state: 'detached', timeout: 10000 });
    await openSync(B);
    await row(B, 'Romanzo').locator('[data-sync-status="ok"]').waitFor({ timeout: 20000 });
    assert.ok(await row(B, 'Romanzo').locator('button:text-is("Esci")').count(), 'Bruno può uscire');
    assert.strictEqual(await row(B, 'Romanzo').locator('button:text-is("Condividi…")').count(), 0, 'Bruno non condivide');
    await shot(B, '4-bruno-scaricato');
    await B.goto(`http://127.0.0.1:${B_PORT}/s/${romanzo}`);
    const tree = B.locator(`li.space[data-space-node="${romanzo}"] .tree .row .title:text-is("Il rifugio")`);
    await tree.waitFor({ timeout: 10000 });
    await tree.click();
    await B.waitForSelector('.pane.active .cs-editor:has-text("nevicava")');
    log('Bruno legge il capitolo di Anna');

    // Anna fa di Bruno un lettore: nell'app di Bruno il testo diventa in sola lettura.
    await openSync(A);
    await row(A, 'Romanzo').locator('button:text-is("Condividi…")').click();
    await A.selectOption('#share-dialog li[data-person="bruno"] select', 'lettore');
    await sleep(500);
    await A.click('#share-dialog [aria-label="Chiudi"]');
    await openSync(B);
    await B.click('#sync-dialog button:text-is("Sincronizza ora")');
    await row(B, 'Romanzo').locator('[data-sync-status="ok"]').waitFor({ timeout: 20000 });
    assert.ok((await row(B, 'Romanzo').textContent()).includes('può leggere'));
    await B.goto(`http://127.0.0.1:${B_PORT}/s/${romanzo}`);
    await tree.waitFor({ timeout: 10000 });
    await tree.click();
    await B.waitForSelector('.pane.active .cs-editor:has-text("nevicava")');
    assert.strictEqual(await B.getAttribute('.pane.active .cs-editor', 'contenteditable'), 'false');
    await B.waitForSelector('#details .details-readonly');
    log('Bruno da lettore: sola lettura');

    // Anna offre lo spazio a Bruno (lei resterebbe editor): Bruno vede l'offerta nel dialogo
    // della sincronizzazione; Anna la ritira.
    await openSync(A);
    await row(A, 'Romanzo').locator('button:text-is("Condividi…")').click();
    await A.click('#share-dialog li[data-person="bruno"] [data-give]');
    await A.click('.choice-dialog button[value="editor"]');
    await A.waitForSelector('.toast:has-text("Hai offerto")', { timeout: 15000 });
    await A.waitForSelector('#share-dialog', { state: 'detached' });
    await openSync(A);
    await row(A, 'Romanzo').locator('button:text-is("Condividi…")').click();
    await A.waitForSelector('#share-dialog .share-handover:has-text("In attesa che bruno")', { timeout: 15000 });
    await shot(A, '4b-cessione-offerta');
    // Bruno: al suo giro, il riquadro della cessione; e l'offerta nel dialogo.
    await openSync(B);
    await B.click('#sync-dialog button:text-is("Sincronizza ora")');
    const handCard = B.locator(`#sync-offers [data-offer="cessione:${romanzo}"]`);
    await handCard.waitFor({ timeout: 30000 });
    assert.strictEqual(await handCard.locator('button:text-is("Accetta lo spazio")').count(), 1);
    await openSync(B);
    const offer = row(B, 'Romanzo').locator('.sync-handover');
    await offer.waitFor({ timeout: 15000 });
    assert.ok((await offer.textContent()).includes('anna ti cede'), await offer.textContent());
    assert.strictEqual(await offer.locator('button:text-is("Accetta lo spazio")').count(), 1);
    await shot(B, '4c-cessione-per-bruno');
    await A.click('#share-dialog .share-handover button');
    await A.waitForSelector('#share-dialog .share-handover', { state: 'detached', timeout: 15000 });
    await A.click('#share-dialog [aria-label="Chiudi"]');
    await openSync(B);
    await row(B, 'Romanzo').locator('[data-sync-status]').waitFor();
    assert.strictEqual(await row(B, 'Romanzo').locator('.sync-handover').count(), 0, 'offerta ritirata');
    await B.click('#sync-dialog button:text-is("Sincronizza ora")');
    await handCard.waitFor({ state: 'detached', timeout: 30000 });
    log('Anna offre lo spazio a Bruno e ritira l\'offerta');

    // Anna toglie Bruno: dal menu ⋮ dello spazio.
    if (await A.locator('#sync-dialog[open]').count()) await A.click('#sync-dialog [aria-label="Chiudi"]');
    const spaceRow = A.locator(`li.space[data-space-node="${romanzo}"] .space-row`);
    await spaceRow.hover();
    await spaceRow.locator('[data-row-menu]').click();
    await A.click('.row-popup button:text-is("Condividi…")');
    await A.waitForSelector('#share-dialog li[data-person="bruno"]');
    await A.locator('#share-dialog li[data-person="bruno"] button:text-is("Togli")').click();
    await A.click('.confirm-dialog button[value="yes"]');
    await A.locator('#share-dialog li[data-person="bruno"]').waitFor({ state: 'detached', timeout: 30000 });
    await shot(A, '5-tolto');
    log('Anna ha tolto Bruno');

    // Bruno: lo spazio non è più sul server per lui; un riquadro lo dice (aveva lo spazio
    // aperto), e la copia qui si elimina.
    const avviso = B.locator('dialog.access-revoked[open]');
    await avviso.waitFor({ timeout: 30000 });
    const testo = await avviso.textContent();
    assert.ok(testo.includes('Romanzo') && testo.includes('eliminata') && testo.includes('Anna'), testo);
    await shot(B, '6-bruno-tolto');
    await avviso.locator('button').click();
    await B.waitForSelector('li.space:has-text("Romanzo")', { state: 'detached', timeout: 10000 });
    log('Bruno: avvisato, spazio eliminato');

    // Bruno cede ad Anna il suo spazio uscendo, con un documento aperto: quando Anna accetta,
    // nell'app di Bruno la scheda si chiude e lo spazio sparisce (1 dicembre 2026).
    const appunti = (await B.locator('li.space:has-text("Appunti di Bruno")').getAttribute('data-space-node'));
    await B.goto(`http://127.0.0.1:${B_PORT}/s/${appunti}`);
    const ar = B.locator(`li.space[data-space-node="${appunti}"] .space-row`); await ar.hover(); await ar.locator('.add-child').click();
    await B.fill('#new-object-dialog input[name=title]', 'Idee'); await B.click('#new-object-dialog button[type=submit]');
    await B.waitForSelector('.tab.active .tab-title:text("Idee")');
    await B.locator('.pane.active .cs-editor').click();
    await B.keyboard.type('Un faro sulla scogliera.');
    await sleep(1200);
    await openSync(B);
    await row(B, 'Appunti').locator('button:text-is("Condividi…")').click();
    await B.fill('#share-dialog input[name=nome]', 'anna');
    await B.selectOption('#share-dialog .share-form select[name=ruolo]', 'editor');
    await B.click('#share-dialog button[type=submit]');
    await B.waitForSelector('.toast:has-text("Condiviso con anna")', { timeout: 20000 });
    await B.waitForSelector('#share-dialog', { state: 'detached' });
    await openSync(B);
    await row(B, 'Appunti').locator('button:text-is("Condividi…")').click();
    await B.click('#share-dialog li[data-person="anna"] [data-give]');
    await B.click('.choice-dialog button[value="esce"]');
    await B.waitForSelector('.toast:has-text("Hai offerto")', { timeout: 15000 });
    if (await B.locator('#sync-dialog[open]').count()) await B.click('#sync-dialog [aria-label="Chiudi"]');
    await B.waitForSelector('.tab .tab-title:text("Idee")');
    if (await A.locator('#share-dialog[open]').count()) await A.click('#share-dialog [aria-label="Chiudi"]');
    await openSync(A);
    await A.click('#sync-dialog button:text-is("Sincronizza ora")');
    await A.click('#sync-dialog [aria-label="Chiudi"]');
    const handA = A.locator(`#sync-offers [data-offer="cessione:${appunti}"]`);
    await handA.waitFor({ timeout: 30000 });
    await handA.locator('button:text-is("Scarica e accetta")').click();
    await A.waitForSelector('.toast:has-text("ora è tuo")', { timeout: 30000 });
    await openSync(B);
    await B.click('#sync-dialog button:text-is("Sincronizza ora")');
    await B.waitForSelector('.toast:has-text("Appunti di Bruno")', { timeout: 30000 });
    await B.waitForSelector(`li.space[data-space-node="${appunti}"]`, { state: 'detached', timeout: 15000 });
    await B.waitForSelector('.tab .tab-title:text("Idee")', { state: 'detached', timeout: 10000 });
    await shot(B, '7-bruno-ha-ceduto');
    log('Bruno ha ceduto lo spazio: la scheda aperta si chiude');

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
