// Prova nel browser delle immagini: inserimento con il pulsante e con il trascinamento,
// didascalia, Invio dopo la didascalia, dimensione, testo alternativo, immagine mancante
// sostituita, esportazione HTML in zip con la cartella images/, elenco delle immagini nei
// dettagli, copia ridotta per lo schermo di un'immagine grande, immagini esterne scaricate.
// Uso: node web/e2e/immagini.cjs <cartella-temporanea> target/debug/scrivistorie
const { chromium } = require('playwright');
const fs = require('fs'); const path = require('path'); const zlib = require('zlib'); const { spawn } = require('child_process');
const assert = require('assert');
const [SP, BIN] = process.argv.slice(2);
const DATA = path.join(SP, 'immagini-data'); const PORT = 47995;
const userSpace = (data) => fs.readdirSync(path.join(data, 'spaces'))
  .find((d) => !/"kind": "trash"/.test(fs.readFileSync(path.join(data, 'spaces', d, 'space.json'), 'utf8')));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log('•', ...a);

/** Un PNG w×h di un colore. */
function png(w, h, rgb) {
  const crcTable = [...Array(256)].map((_, n) => { let c = n; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; return c >>> 0; });
  const crc = (buf) => { let c = 0xffffffff; for (const b of buf) c = crcTable[(c ^ b) & 0xff] ^ (c >>> 8); return (c ^ 0xffffffff) >>> 0; };
  const chunk = (type, data) => {
    const len = Buffer.alloc(4); len.writeUInt32BE(data.length);
    const td = Buffer.concat([Buffer.from(type), data]);
    const c = Buffer.alloc(4); c.writeUInt32BE(crc(td));
    return Buffer.concat([len, td, c]);
  };
  const ihdr = Buffer.alloc(13); ihdr.writeUInt32BE(w, 0); ihdr.writeUInt32BE(h, 4); ihdr[8] = 8; ihdr[9] = 2;
  const row = Buffer.concat([Buffer.from([0]), Buffer.from([...Array(w)].flatMap(() => rgb))]);
  const raw = Buffer.concat([...Array(h)].map(() => row));
  return Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), chunk('IHDR', ihdr), chunk('IDAT', zlib.deflateSync(raw)), chunk('IEND', Buffer.alloc(0))]);
}

(async () => {
  fs.rmSync(DATA, { recursive: true, force: true });
  const files = path.join(SP, 'immagini-file'); fs.mkdirSync(files, { recursive: true });
  const mappa = path.join(files, 'Mappa della valle.png'); fs.writeFileSync(mappa, png(300, 200, [60, 110, 143]));
  const rifugio = path.join(files, 'rifugio.png'); fs.writeFileSync(rifugio, png(120, 160, [143, 90, 60]));
  const srv = spawn(BIN, ['--data', DATA, '--bind', `127.0.0.1:${PORT}`, '--token', 't', '--no-browser'], {
    stdio: 'ignore',
    // Le immagini esterne si scaricano solo da indirizzi pubblici; il sito della prova è su 127.0.0.1.
    env: { ...process.env, SCRIVISTORIE_PROVA_IMMAGINI_LOCALI: '1' },
  });
  await sleep(1000);
  const browser = await chromium.launch(); const page = await browser.newPage({ viewport: { width: 1300, height: 900 } });
  const errs = []; page.on('pageerror', (e) => errs.push(e.message));
  const objects = () => {
    const dir = path.join(DATA, 'spaces', userSpace(DATA), 'objects');
    return fs.readdirSync(dir).filter((f) => f.endsWith('.json') && !f.startsWith('.')).map((f) => JSON.parse(fs.readFileSync(path.join(dir, f))));
  };
  const body = (title) => objects().find((x) => x.fields.titolo === title).body;
  const waitBody = async (title, pred, what) => {
    for (let i = 0; i < 40; i++) { const b = body(title); if (pred(b)) return b; await sleep(150); }
    throw new Error(`${what}: ${JSON.stringify(body(title))}`);
  };
  const tb = (cmd) => page.locator(`.pane.active .toolbar [data-cmd="${cmd}"]`);
  try {
    await page.goto(`http://127.0.0.1:${PORT}/?token=t`);
    await page.fill('#space-name', 'S'); await page.click('.new-space button[type=submit]'); await page.waitForURL(/\/s\//);
    const space = page.url().match(/\/s\/([0-9a-f-]+)/)[1];
    const r = page.locator('.space-row').first(); await r.hover(); await r.locator('.add-child').click();
    await page.fill('#new-object-dialog input[name=title]', 'Testo'); await page.click('#new-object-dialog button[type=submit]');
    await page.waitForSelector('.pane.active .toolbar');
    const ed = page.locator('.pane.active .cs-editor'); await ed.click();
    await page.keyboard.type('Prima.');

    // Pulsante 🖼: si sceglie il file, l'immagine va dopo il paragrafo.
    const [chooser] = await Promise.all([page.waitForEvent('filechooser'), tb('image').click()]);
    await chooser.setFiles(mappa);
    await page.waitForFunction(() => { const i = document.querySelector('.pane.active .cs-figure-img'); return i && i.complete && i.naturalWidth === 300; });
    let b = await waitBody('Testo', (x) => x.some((y) => y.type === 'image'), 'immagine salvata');
    const img = b.find((y) => y.type === 'image');
    log('immagine:', JSON.stringify(img));
    assert.ok(/^media\/[0-9a-f]{32}\.png$/.test(img.src));
    assert.deepStrictEqual([img.width, img.height, img.name], [300, 200, 'Mappa della valle.png']);
    assert.ok(fs.existsSync(path.join(DATA, 'spaces', userSpace(DATA), img.src)), 'file nella cartella media/');
    // In fondo l'editor tiene un paragrafo vuoto per scrivere dopo l'immagine, ma non si salva.
    assert.deepStrictEqual(b.map((y) => y.type), ['paragraph', 'image']);

    // Didascalia, poi Invio: un paragrafo nuovo dopo l'immagine.
    await page.click('.pane.active .cs-figcaption');
    await page.keyboard.type('La valle di ');
    await page.keyboard.press('Control+i'); await page.keyboard.type('Fassa'); await page.keyboard.press('Control+i');
    await page.keyboard.press('Enter'); await page.keyboard.type('Dopo.');
    b = await waitBody('Testo', (x) => x.length === 3 && x[2].type === 'paragraph' && x[2].content.length, 'didascalia e paragrafo');
    assert.deepStrictEqual(b[1].caption, [{ text: 'La valle di ' }, { text: 'Fassa', marks: ['em'] }]);

    // Dimensione e testo alternativo dalla barra dell'immagine.
    const frame = page.locator('.pane.active .cs-figure-frame').first();
    await frame.hover(); await frame.locator('.cs-figure-size[data-size="small"]').click();
    await frame.hover(); await frame.locator('.cs-figure-alt').click();
    await page.fill('.pane.active .cs-figure-alt-input', 'Mappa della valle con il rifugio'); await page.keyboard.press('Enter');
    b = await waitBody('Testo', (x) => x[1].size === 'small' && x[1].alt, 'dimensione e alt');
    assert.strictEqual(b[1].alt, 'Mappa della valle con il rifugio');
    const w = await page.locator('.pane.active .cs-figure-frame').first().evaluate((e) => {
      // Rispetto alla larghezza del testo (la pagina ha un margine interno).
      const ed = e.closest('.cs-editor'); const cs = getComputedStyle(ed);
      return e.getBoundingClientRect().width / (ed.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight));
    });
    log('larghezza relativa:', w.toFixed(2)); assert.ok(w > 0.28 && w < 0.38);

    // Trascinamento di un file dal computer: un'immagine nuova nel punto di rilascio.
    const data = fs.readFileSync(rifugio).toString('base64');
    await page.evaluate(async (b64) => {
      const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
      const dt = new DataTransfer(); dt.items.add(new File([bytes], 'rifugio.png', { type: 'image/png' }));
      const target = [...document.querySelectorAll('.pane.active .cs-editor p')].pop();
      const r = target.getBoundingClientRect();
      target.dispatchEvent(new DragEvent('drop', { dataTransfer: dt, bubbles: true, cancelable: true, clientX: r.left + 5, clientY: r.top + 5 }));
    }, data);
    b = await waitBody('Testo', (x) => x.filter((y) => y.type === 'image').length === 2, 'immagine trascinata');
    // Aprire un documento che finisce con un'immagine non lo modifica.
    const before = fs.statSync(path.join(DATA, 'spaces', userSpace(DATA), 'objects', objects().find((x) => x.fields.titolo === 'Testo').id + '.json')).mtimeMs;
    log('blocchi:', b.map((y) => y.type).join(', '));
    assert.strictEqual(b.filter((y) => y.type === 'image')[1].name, 'rifugio.png');

    // Un'immagine mancante (per esempio da un'importazione): segnaposto e scelta del file.
    await page.evaluate(async (s) => {
      await fetch(`/api/spaces/${s}/objects`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, credentials: 'same-origin',
        body: JSON.stringify({ type: 'nota', fields: { titolo: 'Importata' }, body: [{ id: '0190c8a0-0000-7000-8000-0000000000aa', type: 'image', src: 'Pictures/perduta.jpg', alt: 'Foto perduta' }] }) });
    }, space);
    await page.reload(); await page.waitForSelector('.space-row');
    await page.locator('.row[data-open]', { hasText: 'Importata' }).first().click();
    await page.waitForSelector('.pane.active .cs-figure.is-missing');
    // Nei dettagli l'immagine mancante, con da dove veniva.
    await page.waitForSelector('#details .image-list li.missing');
    assert.ok((await page.textContent('#details .image-list li.missing')).includes('Pictures/perduta.jpg'));
    const missingText = await page.locator('.pane.active .cs-figure-missing').innerText();
    log('mancante:', missingText.replace(/\n/g, ' | '));
    assert.ok(!missingText.includes('null'), missingText);
    assert.ok(missingText.includes('Foto perduta') && missingText.includes('Pictures/perduta.jpg'));
    const [chooser2] = await Promise.all([page.waitForEvent('filechooser'), page.click('.pane.active .cs-figure-choose')]);
    await chooser2.setFiles(rifugio);
    b = await waitBody('Importata', (x) => x[0].src.startsWith('media/'), 'mancante sostituita');
    assert.strictEqual(b[0].alt, 'Foto perduta', 'il testo alternativo resta');
    assert.ok(!('source' in b[0]));
    await page.waitForFunction(() => !document.querySelector('.pane.active .cs-figure.is-missing'));
    await page.waitForSelector('#details .image-list li:not(.missing) img');
    log('dettagli: la mancante sostituita ha la miniatura');

    // Esportazione HTML: uno zip con la pagina e la cartella images/.
    const testo = objects().find((x) => x.fields.titolo === 'Testo').id;
    const exp = await page.evaluate(async ([s, id]) => {
      const r = await fetch(`/api/spaces/${s}/objects/${id}/export?format=html`, { credentials: 'same-origin' });
      const buf = new Uint8Array(await r.arrayBuffer());
      return { type: r.headers.get('content-type'), disp: r.headers.get('content-disposition'), text: new TextDecoder('latin1').decode(buf) };
    }, [space, testo]);
    log('esportazione:', exp.type, exp.disp);
    assert.strictEqual(exp.type, 'application/zip');
    assert.ok(exp.text.includes('Testo.html') && exp.text.includes('images/Mappa-della-valle.png') && exp.text.includes('images/rifugio.png'));

    await page.locator('.row[data-open]', { hasText: 'Testo' }).first().click();
    await page.waitForFunction(() => [...document.querySelectorAll('.pane.active .cs-figure-img')].every((i) => i.complete && i.naturalWidth > 0));
    // Nei dettagli l'elenco delle immagini, con le miniature (copie ridotte); un clic porta
    // all'immagine.
    await page.waitForSelector('#details .details-head h2:text-is("Testo")');
    await page.waitForSelector('#details .image-list li img');
    const items = await page.$$eval('#details .image-list li', (l) => l.map((li) => [li.textContent.replace(/\s+/g, ' ').trim(), li.querySelector('img')?.getAttribute('src')]));
    log('immagini nei dettagli:', JSON.stringify(items));
    assert.strictEqual(items.length, 2);
    assert.ok(items[0][0].includes('La valle di Fassa') && items[1][0].includes('rifugio.png'));
    assert.ok(items.every(([, src]) => src && src.endsWith('?w=240')));
    await page.click('#details .image-list li:last-child a');
    await page.waitForFunction(() => {
      const f = [...document.querySelectorAll('.pane.active .cs-figure')].pop();
      const sel = getSelection();
      return sel.anchorNode && f.contains(sel.anchorNode);
    });
    await page.locator('.pane.active .cs-figure-img').last().click(); await sleep(1500);
    const after = fs.statSync(path.join(DATA, 'spaces', userSpace(DATA), 'objects', testo + '.json')).mtimeMs;
    assert.strictEqual(after, before, 'aprire e cliccare non riscrive il file');
    await page.screenshot({ path: path.join(SP, 'immagini.png') });

    // Un'immagine grande: nell'editor la copia ridotta (lato lungo 1600 px), che resta nella
    // cache; il file in media/ è l'originale.
    const grande = fs.readFileSync((() => { const f = path.join(files, 'grande.png'); fs.writeFileSync(f, png(2400, 300, [90, 140, 90])); return f; })()).toString('base64');
    await page.evaluate(async (b64) => {
      const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
      const dt = new DataTransfer(); dt.items.add(new File([bytes], 'grande.png', { type: 'image/png' }));
      const target = document.querySelector('.pane.active .cs-editor p');
      const r = target.getBoundingClientRect();
      target.dispatchEvent(new DragEvent('drop', { dataTransfer: dt, bubbles: true, cancelable: true, clientX: r.left + 5, clientY: r.top + 5 }));
    }, grande);
    b = await waitBody('Testo', (x) => x.filter((y) => y.type === 'image').length === 3, 'immagine grande');
    const big = b.find((y) => y.name === 'grande.png');
    assert.strictEqual(big.width, 2400);
    await page.waitForFunction(() => [...document.querySelectorAll('.pane.active .cs-figure-img')].some((i) => i.complete && i.naturalWidth === 1600));
    const stem = big.src.slice('media/'.length, -'.png'.length);
    assert.ok(fs.existsSync(path.join(DATA, 'cache-immagini', `${stem}-1600.jpg`)), 'copia ridotta nella cache');
    log('immagine grande: nell\'editor la copia di 1600 px');

    // Immagini esterne (da un'importazione): «Scarica» nel segnaposto, e tutte insieme dai
    // dettagli.
    const sito = require('http').createServer((req, res) => {
      if (req.url.startsWith('/foto/')) { res.writeHead(200, { 'content-type': 'image/png' }); res.end(png(80, 60, [200, 180, 40])); } else { res.writeHead(404); res.end(); }
    });
    await new Promise((r) => sito.listen(0, '127.0.0.1', r));
    const base = `http://127.0.0.1:${sito.address().port}`;
    await page.evaluate(async ([s, base]) => {
      const img = (n, src) => ({ id: `0190c8a0-0000-7000-8000-0000000001${n}`, type: 'image', src, alt: `Foto ${n}` });
      await fetch(`/api/spaces/${s}/objects`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, credentials: 'same-origin',
        body: JSON.stringify({ type: 'nota', fields: { titolo: 'Dal web' }, body: [img('a1', `${base}/foto/uno.png`), img('a2', `${base}/foto/due.png`), img('a3', `${base}/manca.png`)] }) });
    }, [space, base]);
    await page.reload(); await page.waitForSelector('.space-row');
    await page.locator('.row[data-open]', { hasText: 'Dal web' }).first().click();
    await page.waitForSelector('.pane.active .cs-figure.is-missing .cs-figure-download');
    await page.locator('.pane.active .cs-figure-download').first().click();
    b = await waitBody('Dal web', (x) => x[0].src.startsWith('media/'), 'esterna scaricata');
    assert.deepStrictEqual([b[0].width, b[0].name, b[0].alt], [80, 'uno.png', 'Foto a1']);
    await page.waitForSelector('#details [data-action="download-images"]:text("Scarica le 2 immagini esterne")');
    await page.click('#details [data-action="download-images"]');
    b = await waitBody('Dal web', (x) => x[1].src.startsWith('media/'), 'esterne scaricate');
    assert.ok(b[2].src.endsWith('/manca.png'), 'quella che non c\'è resta com\'era');
    await page.waitForSelector('.toast:has-text("non scaricate 1")');
    sito.close();
    log('immagini esterne scaricate; quella che non c\'è resta segnaposto');
    assert.deepStrictEqual(errs, []);
    console.log('OK');
  } catch (e) {
    console.error('ERRORE', e.message, errs); process.exitCode = 1;
    await page.screenshot({ path: path.join(SP, 'immagini.png') });
  } finally { await browser.close(); srv.kill(); }
})();
