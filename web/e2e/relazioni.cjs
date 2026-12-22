// Prova nel browser delle relazioni dichiarate: sezioni per relazione dai due lati (Personaggi /
// Appare in), ricerca limitata ai tipi ammessi, tastiera, riordino, collegamento dal lato
// inverso, relazioni libere, relazioni dell'albero (Libro / Capitoli), con i file controllati.
// Uso: node web/e2e/relazioni.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'relazioni-data'); const PORT = 47996;
// La cartella dello spazio creato dalla prova (non quella del cestino).
const userSpace = (data) => fs.readdirSync(path.join(data, 'spaces'))
  .find((d) => !/"kind": "trash"/.test(fs.readFileSync(path.join(data, 'spaces', d, 'space.json'), 'utf8')));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], { stdio: 'ignore' }); await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1300, height: 900 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const row = (t) => page.locator('.tree .row', { has: page.locator(`.title:text-is("${t}")`) });
  const fileOf = (title) => {
    const dir = path.join(DATA, 'spaces', userSpace(DATA), 'objects');
    return fs.readdirSync(dir).filter((f) => f.endsWith('.json') && !f.startsWith('.'))
      .map((f) => JSON.parse(fs.readFileSync(path.join(dir, f)))).find((o) => (o.fields.titolo || o.fields.nome) === title);
  };
  const idOf = (title) => fileOf(title).id;
  const create = async (type, title) => {
    const r = page.locator('.space-row').first(); await r.hover(); await r.locator('.add-child').click();
    await page.selectOption('#new-object-dialog select[name=type]', type);
    await page.fill('#new-object-dialog input[name=title]', title); await page.click('#new-object-dialog button[type=submit]');
    await page.waitForSelector(`.tab.active .tab-title:text("${title}")`);
    await page.waitForSelector(`#details h2:has-text("${title}"), #details input[value="${title}"]`).catch(() => {});
  };
  const open = async (title) => { await row(title).click(); await page.waitForSelector(`#details [data-field] input[value="${title}"]`); };
  const section = (rel, side) => page.locator(`#details .rel-section[data-rel="${rel}"][data-side="${side}"]`);
  const items = async (rel, side) => section(rel, side).locator('.rel-item > a').allTextContents();
  // Apre il modulo di una sezione (vuota o con "+ Aggiungi"), cerca e sceglie con il mouse.
  const linkVia = async (rel, side, query, pick, button = 'Collega') => {
    const sec = section(rel, side);
    await sec.locator(':scope > summary, .rel-more > summary').first().click();
    const form = sec.locator('form.rel-link');
    await form.locator('.rel-search').fill('');
    await form.locator('.rel-search').type(query);
    await form.locator(`.rel-results li[data-id]:has-text("${pick}")`).click();
    await form.locator(`button[type=submit]:has-text("${button}")`).click();
  };
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'Romanzi'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    await create('personaggio', 'Anna'); await create('personaggio', 'Bruno'); await create('luogo', 'Barcellona');
    await create('scena', 'Stazione');

    // Una scena senza collegamenti: le relazioni previste sono pronte, ciascuna con il suo modulo.
    const empty = await page.$$eval('#details .rel-section-empty > summary, #details .rel-section-free > summary', (l) => l.map((s) => s.textContent.trim()));
    log('sezioni vuote della scena:', empty.join(' · '));
    for (const want of ['+ Capitolo', '+ Racconto', '+ Personaggi', '+ Luoghi', '+ Oggetti', '+ Relazione']) assert.ok(empty.includes(want), want);

    // La ricerca propone solo i tipi ammessi: "Ba" trova Barcellona (luogo) ma non nei Personaggi.
    await section('personaggi', 'out').locator('summary').click();
    const pform = section('personaggi', 'out').locator('form.rel-link');
    assert.strictEqual(await pform.locator('.rel-search').getAttribute('placeholder'), 'cerca: personaggio…');
    await pform.locator('.rel-search').type('Barc');
    await page.waitForSelector('#details .rel-section[data-rel="personaggi"] .rel-results li.empty');
    // Senza scegliere dall'elenco il modulo non parte.
    await pform.locator('.rel-search').press('Escape');
    await pform.locator('button[type=submit]').click(); await sleep(300);
    assert.ok(!fileOf('Stazione').rel);
    await pform.locator('.rel-search').fill(''); await pform.locator('.rel-search').type('Ann');
    await pform.locator('.rel-results li[data-id]:has-text("Anna")').click();
    await pform.locator('button[type=submit]').click();
    await page.waitForSelector('#details .rel-section[data-rel="personaggi"][data-side="out"] .rel-item a:text("Anna")');
    // Con la tastiera, da "+ Aggiungi".
    await section('personaggi', 'out').locator('.rel-more > summary').click();
    await section('personaggi', 'out').locator('.rel-search').type('Bru');
    await page.waitForSelector('#details .rel-section[data-rel="personaggi"] .rel-results li[data-id]');
    await page.keyboard.press('Enter'); await page.keyboard.press('Enter');
    await page.waitForSelector('#details .rel-section[data-rel="personaggi"] .rel-item a:text("Bruno")');
    assert.deepStrictEqual(await items('personaggi', 'out'), ['Anna', 'Bruno']);
    // Riordino: Bruno su.
    await section('personaggi', 'out').locator('.rel-item:has(a:text("Bruno"))').hover();
    await section('personaggi', 'out').locator('.rel-item:has(a:text("Bruno")) button[name=delta][value="-1"]').click();
    await page.waitForFunction(() => [...document.querySelectorAll('#details .rel-section[data-rel="personaggi"] .rel-item > a')].map((a) => a.textContent)[0] === 'Bruno');
    assert.deepStrictEqual(fileOf('Stazione').rel.personaggi, [idOf('Bruno'), idOf('Anna')]);
    // Il luogo, poi un tentativo di aggiungere un luogo ai personaggi via API: rifiutato.
    await linkVia('luogo', 'out', 'Barc', 'Barcellona');
    await page.waitForSelector('#details .rel-section[data-rel="luogo"][data-side="out"] .rel-item a:text("Barcellona")');
    const bad = await page.evaluate(async ([space, scena, luogo]) => {
      const r = await fetch(`/api/spaces/${space}/ops`, { method: 'POST', headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ object: scena, ops: [{ op: 'add_relation', rel: 'personaggi', target: luogo }] }) });
      return [r.status, (await r.json()).message];
    }, [userSpace(DATA), idOf('Stazione'), idOf('Barcellona')]);
    log('luogo tra i personaggi:', bad.join(' — '));
    assert.strictEqual(bad[0], 400);
    await page.screenshot({ path: path.join(SP, 'relazioni.png') });

    // Dal lato di Anna: "Appare in"; togliere da qui scrive nel file della scena.
    await open('Anna');
    assert.deepStrictEqual(await items('personaggi', 'in'), ['Stazione']);
    await section('personaggi', 'in').locator('.rel-item').hover();
    await section('personaggi', 'in').locator('.rel-remove button').click();
    await page.waitForSelector('#details .rel-section-empty[data-rel="personaggi"][data-side="in"]');
    assert.deepStrictEqual(fileOf('Stazione').rel.personaggi, [idOf('Bruno')]);
    // E aggiungere da qui: "+ Appare in" → Stazione, scritto nel file della scena.
    await linkVia('personaggi', 'in', 'Staz', 'Stazione');
    await page.waitForSelector('#details .rel-section[data-rel="personaggi"][data-side="in"] .rel-item a:text("Stazione")');
    assert.deepStrictEqual(fileOf('Stazione').rel.personaggi, [idOf('Bruno'), idOf('Anna')]);
    assert.ok(!fileOf('Anna').rel || !Object.keys(fileOf('Anna').rel).length, 'il collegamento sta solo nel file della scena');

    // Una relazione libera: si vede con il segno "libera" dai due lati.
    await page.locator('#details .rel-section-free > summary').click();
    const free = page.locator('#details .rel-section-free form');
    await free.locator('input[name=rel]').fill('amica');
    await free.locator('.rel-search').type('Bru');
    await free.locator('.rel-results li[data-id]:has-text("Bruno")').click();
    await free.locator('button[type=submit]').click();
    await page.waitForSelector('#details .rel-section[data-rel="amica"][data-side="out"] .rel-free');
    await open('Bruno');
    assert.deepStrictEqual(await items('amica', 'in'), ['Anna']);
    await section('amica', 'in').locator('.rel-item').hover();
    await section('amica', 'in').locator('.rel-remove button').click();
    await page.waitForFunction(() => !document.querySelector('#details .rel-section[data-rel="amica"]'));
    assert.ok(!fileOf('Anna').rel || !fileOf('Anna').rel.amica, 'relazione vuota tolta dal file');

    // Albero: un capitolo alla radice va dentro un libro da "+ Libro"; il libro mostra "Capitoli".
    await create('libro', 'Il rifugio'); await create('capitolo', 'Uno');
    await linkVia('libro_capitolo', 'parent', 'rifug', 'Il rifugio', 'Sposta qui');
    await page.waitForSelector('#details .rel-section[data-rel="libro_capitolo"][data-side="parent"] .rel-item a:text("Il rifugio")');
    assert.deepStrictEqual(fileOf('Il rifugio').rel.figli, [idOf('Uno')]);
    await open('Il rifugio');
    assert.deepStrictEqual(await items('libro_capitolo', 'children'), ['Uno']);
    // "Nuovo…" nella sezione apre il dialogo con il tipo e il genitore giusti.
    await section('libro_capitolo', 'children').locator('.rel-more > summary').click();
    await section('libro_capitolo', 'children').locator('button[data-action=new-object]').click();
    await page.waitForSelector('#new-object-dialog[open]');
    assert.strictEqual(await page.inputValue('#new-object-dialog select[name=type]'), 'capitolo');
    assert.strictEqual(await page.textContent('#new-object-dialog .dialog-parent strong'), 'Il rifugio');
    await page.fill('#new-object-dialog input[name=title]', 'Due'); await page.click('#new-object-dialog button[type=submit]');
    await page.waitForSelector('.tab.active .tab-title:text("Due")');
    assert.deepStrictEqual(fileOf('Il rifugio').rel.figli, [idOf('Uno'), idOf('Due')]);

    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error('ERRORE', e.message, errs); process.exitCode = 1;
    await page.screenshot({ path: path.join(SP, 'relazioni.png') });
  } finally { await browser.close(); srv.kill(); }
})();
