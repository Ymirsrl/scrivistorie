//! I testi tradotti che portano un po' di formattazione (`<kbd>`, `<strong>`, `<em>`, `<code>`)
//! non arrivano mai alla pagina come HTML arbitrario: [`sanitize`] fa l'escape di tutto e
//! ripristina soltanto i tag ammessi, senza attributi e ben annidati. Così un pacchetto di
//! lingua scaricato da fuori non può inserire script, immagini o collegamenti nella pagina.
//!
//! Gli identificativi dei messaggi mostrati in questo modo sono in [`crate::HTML_MESSAGES`]
//! (nei modelli con il filtro `t_html`, nel frontend con `tHtml`).

/// I tag ammessi nei testi tradotti.
const ALLOWED: &[&str] = &["kbd", "strong", "em", "code"];

/// Un tag trovato nel testo: `<…>` senza altri `<` dentro.
struct Tag<'a> {
    /// La posizione del `<` nel testo, in byte.
    start: usize,
    /// La posizione dopo il `>`, in byte.
    end: usize,
    /// Il tag com'è scritto, `<` e `>` compresi.
    raw: &'a str,
    /// Il nome, se è esattamente un tag ammesso (apertura o chiusura, senza attributi).
    name: Option<&'static str>,
    /// Se comincia con `</`.
    closing: bool,
    /// Se è ammesso e ben annidato: da ripristinare.
    good: bool,
}

/// Trova i tag del testo e segna quelli ammessi e ben annidati (ognuno chiuso nell'ordine giusto).
fn scan(text: &str) -> Vec<Tag<'_>> {
    let mut tags = Vec::new();
    let mut from = 0;
    while let Some(i) = text[from..].find('<') {
        let start = from + i;
        // Il tag finisce al primo `>`, purché prima non ci sia un altro `<`.
        let rest = &text[start + 1..];
        match rest.find(['<', '>']) {
            Some(j) if rest.as_bytes()[j] == b'>' => {
                let end = start + 1 + j + 1;
                let raw = &text[start..end];
                let inner = &raw[1..raw.len() - 1];
                let (closing, name) = match inner.strip_prefix('/') {
                    Some(n) => (true, n),
                    None => (false, inner),
                };
                let name = ALLOWED.iter().copied().find(|a| *a == name);
                tags.push(Tag { start, end, raw, name, closing, good: false });
                from = end;
            }
            // Un `<` senza `>` prima del prossimo `<`: non è un tag, si riparte da lì.
            _ => from = start + 1,
        }
    }
    let mut open: Vec<usize> = Vec::new();
    for k in 0..tags.len() {
        let Some(name) = tags[k].name else { continue };
        if !tags[k].closing {
            open.push(k);
        } else if open.last().is_some_and(|&o| tags[o].name == Some(name)) {
            let o = open.pop().expect("controllato sopra");
            tags[o].good = true;
            tags[k].good = true;
        }
    }
    tags
}

/// Fa l'escape di un pezzo di testo.
fn escape_into(out: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
}

/// Il testo semplice come HTML: l'escape di tutto, nessun tag ammesso.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    escape_into(&mut out, text);
    out
}

/// Il testo come HTML sicuro: tutto con l'escape, tranne i tag `<kbd>`, `<strong>`, `<em>` e
/// `<code>` esatti (senza attributi), aperti e chiusi nell'ordine giusto.
pub fn sanitize(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut pos = 0;
    for t in scan(text).iter().filter(|t| t.good) {
        escape_into(&mut out, &text[pos..t.start]);
        out.push_str(t.raw);
        pos = t.end;
    }
    escape_into(&mut out, &text[pos..]);
    out
}

/// I tag del testo che [`sanitize`] non lascia passare (per gli avvisi di chi scrive una
/// traduzione): quelli fuori dall'insieme, con attributi, non chiusi o mal annidati.
pub fn disallowed_tags(text: &str) -> Vec<String> {
    scan(text).into_iter().filter(|t| !t.good).map(|t| t.raw.to_owned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    /// I file con l'estensione sotto `dir`, senza le cartelle escluse.
    fn files(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                if !p.ends_with("node_modules") && !p.ends_with("dist") {
                    files(&p, ext, out);
                }
            } else if p.extension().is_some_and(|e| e == ext) {
                out.push(p);
            }
        }
    }

    #[test]
    fn sanitize_lascia_solo_i_tag_ammessi() {
        assert_eq!(sanitize("Scrivi <kbd>[[</kbd>"), "Scrivi <kbd>[[</kbd>");
        assert_eq!(sanitize("<img src=x onerror=alert(1)>"), "&lt;img src=x onerror=alert(1)&gt;");
        assert_eq!(sanitize("<strong class=\"x\">a</strong>"), "&lt;strong class=&quot;x&quot;&gt;a&lt;/strong&gt;");
        assert_eq!(sanitize("--config-dir <cartella>"), "--config-dir &lt;cartella&gt;");
        assert_eq!(sanitize("<em>non chiuso"), "&lt;em&gt;non chiuso");
        assert_eq!(sanitize("a & b &copy;"), "a &amp; b &amp;copy;");
        assert_eq!(sanitize("<strong><em>x</em></strong>"), "<strong><em>x</em></strong>");
        assert_eq!(sanitize("<em><strong>x</em></strong>"), "&lt;em&gt;<strong>x&lt;/em&gt;</strong>");
        assert_eq!(sanitize("<script>x</script><"), "&lt;script&gt;x&lt;/script&gt;&lt;");
    }

    #[test]
    fn disallowed_tags_elenca_i_tag_non_ammessi() {
        assert!(disallowed_tags("Scrivi <kbd>[[</kbd> e <strong>vai</strong>").is_empty());
        assert_eq!(disallowed_tags("<img src=x> <em>a"), vec!["<img src=x>", "<em>"]);
    }

    #[test]
    fn i_messaggi_html_di_it_ed_en_usano_solo_tag_ammessi() {
        let _g = crate::registro::tests::lettura();
        for lang in ["it", "en"] {
            for id in crate::HTML_MESSAGES {
                let text = crate::tr_in(lang, id, None);
                assert_ne!(text, *id, "{lang}: il messaggio {id} manca");
                assert!(disallowed_tags(&text).is_empty(), "{lang}/{id}: tag non ammessi in «{text}»");
            }
        }
    }

    #[test]
    fn html_messages_coincide_con_i_template_e_il_frontend() {
        let _g = crate::registro::tests::lettura();
        // Gli id prima di `|t_html` nei modelli (`"id"|t_html`) e dopo `tHtml(` nel JS (`tHtml('id'`).
        let mut used = std::collections::BTreeSet::new();
        let mut tpl = Vec::new();
        files(&root().join("crates/cs-web/templates"), "html", &mut tpl);
        for p in tpl {
            let text = std::fs::read_to_string(p).unwrap();
            for (i, _) in text.match_indices("|t_html") {
                let before = text[..i].strip_suffix('"').expect("`|t_html` dopo un id tra virgolette");
                used.insert(before[before.rfind('"').unwrap() + 1..].to_owned());
            }
        }
        let mut js = Vec::new();
        files(&root().join("web/src"), "js", &mut js);
        for p in js {
            if p.ends_with("i18n.js") {
                continue;
            }
            let text = std::fs::read_to_string(p).unwrap();
            for (i, _) in text.match_indices("tHtml('") {
                let rest = &text[i + 7..];
                used.insert(rest[..rest.find('\'').unwrap()].to_owned());
            }
        }
        let known: std::collections::BTreeSet<String> = crate::HTML_MESSAGES.iter().map(|s| (*s).to_owned()).collect();
        assert_eq!(used, known, "HTML_MESSAGES e gli usi di `t_html`/`tHtml` devono coincidere");
    }

    /// Un template: se il suo testo contiene `<`, e gli intervalli delle sue espressioni `${…}`.
    type Template = (bool, Vec<(usize, usize)>);

    /// Il sorgente JS con commenti, stringhe e testo dei template coperti da spazi (le espressioni
    /// `${…}` restano), e per ogni template se il suo testo contiene `<` con gli intervalli delle
    /// sue espressioni. Basta per le prove, non è un parser completo.
    fn maschera_js(src: &str) -> (Vec<u8>, Vec<Template>) {
        let b = src.as_bytes();
        let mut out = b.to_vec();
        let mut templates = Vec::new();
        let mut i = 0;
        // Pila: per ogni template aperto (indice in `templates`, profondità delle graffe nella sua espressione).
        let mut pila: Vec<(usize, usize, usize)> = Vec::new(); // (template, graffe, inizio espressione)
        let copri = |out: &mut Vec<u8>, a: usize, z: usize| {
            for c in &mut out[a..z] {
                *c = b' ';
            }
        };
        // Legge il testo di un template da `i` (dopo il backtick o la `}`) fino a `${` o al backtick finale.
        fn testo_template(b: &[u8], mut i: usize) -> (usize, bool, bool) {
            // (fine, apre_espressione, contiene <)
            let mut lt = false;
            while i < b.len() {
                match b[i] {
                    b'\\' => i += 2,
                    b'`' => return (i + 1, false, lt),
                    b'$' if b.get(i + 1) == Some(&b'{') => return (i + 2, true, lt),
                    c => {
                        lt |= c == b'<';
                        i += 1;
                    }
                }
            }
            (i, false, lt)
        }
        let mut prec = b'(';
        while i < b.len() {
            let c = b[i];
            match c {
                b'/' if b.get(i + 1) == Some(&b'/') => {
                    let z = src[i..].find('\n').map_or(b.len(), |n| i + n);
                    copri(&mut out, i, z);
                    i = z;
                    continue;
                }
                b'/' if b.get(i + 1) == Some(&b'*') => {
                    let z = src[i + 2..].find("*/").map_or(b.len(), |n| i + 2 + n + 2);
                    copri(&mut out, i, z);
                    i = z;
                    continue;
                }
                b'/' if b"(,=:[!&|?{};+-*%<>~^".contains(&prec) || src[..i].trim_end().ends_with("return") => {
                    // Un'espressione regolare.
                    let mut j = i + 1;
                    let mut classe = false;
                    while j < b.len() && b[j] != b'\n' {
                        match b[j] {
                            b'\\' => j += 1,
                            b'[' => classe = true,
                            b']' => classe = false,
                            b'/' if !classe => break,
                            _ => {}
                        }
                        j += 1;
                    }
                    copri(&mut out, i + 1, j.min(b.len()));
                    i = j + 1;
                    prec = b'/';
                    continue;
                }
                b'\'' | b'"' => {
                    let mut j = i + 1;
                    while j < b.len() && b[j] != c && b[j] != b'\n' {
                        j += if b[j] == b'\\' { 2 } else { 1 };
                    }
                    copri(&mut out, i + 1, j.min(b.len()));
                    i = j + 1;
                    prec = c;
                    continue;
                }
                b'`' => {
                    templates.push((false, Vec::new()));
                    let t = templates.len() - 1;
                    let (fine, apre, lt) = testo_template(b, i + 1);
                    copri(&mut out, i + 1, if apre { fine - 2 } else { fine - 1 });
                    templates[t].0 |= lt;
                    i = fine;
                    if apre {
                        pila.push((t, 0, fine));
                    }
                    prec = b'`';
                    continue;
                }
                b'{' => {
                    if let Some(top) = pila.last_mut() {
                        top.1 += 1;
                    }
                }
                b'}' => {
                    if let Some(&(t, 0, inizio)) = pila.last() {
                        pila.pop();
                        templates[t].1.push((inizio, i));
                        let (fine, apre, lt) = testo_template(b, i + 1);
                        copri(&mut out, i + 1, if apre { fine - 2 } else { fine - 1 });
                        templates[t].0 |= lt;
                        i = fine;
                        if apre {
                            pila.push((t, 0, fine));
                        }
                        prec = b'`';
                        continue;
                    }
                    if let Some(top) = pila.last_mut() {
                        top.1 -= 1;
                    }
                }
                _ => {}
            }
            if !c.is_ascii_whitespace() {
                prec = c;
            }
            i += 1;
        }
        (out, templates)
    }

    /// Le chiamate `t(`/`tr(` in `codice[a..z]` (già mascherato) non chiuse in una funzione d'escape.
    fn traduzioni_senza_escape(codice: &[u8], a: usize, z: usize) -> Vec<usize> {
        let s = std::str::from_utf8(&codice[a..z]).unwrap_or("");
        let b = s.as_bytes();
        s.match_indices("t(")
            .chain(s.match_indices("tr("))
            .filter(|&(i, _)| {
                i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b"_.$".contains(&b[i - 1]))
            })
            .filter(|&(i, _)| {
                let prima = s[..i].trim_end();
                !["esc(", "escapeHtml(", "sanitizeHtml("].iter().any(|f| prima.ends_with(f))
            })
            .map(|(i, _)| a + i)
            .collect()
    }

    /// I punti (righe) dove un testo tradotto entra in HTML senza escape: in un template con `<`,
    /// o nell'argomento di `innerHTML`, `outerHTML`, `srcdoc`, `insertAdjacentHTML`,
    /// `document.write`, `printHtml`.
    fn html_con_traduzioni(src: &str) -> Vec<usize> {
        let (codice, templates) = maschera_js(src);
        let mut trovati = Vec::new();
        for (lt, espressioni) in &templates {
            if *lt {
                for &(a, z) in espressioni {
                    trovati.extend(traduzioni_senza_escape(&codice, a, z));
                }
            }
        }
        let testo = String::from_utf8_lossy(&codice).into_owned();
        for sink in ["innerHTML", "outerHTML", "srcdoc", "insertAdjacentHTML", "document.write", "printHtml"] {
            for (i, _) in testo.match_indices(sink) {
                // L'espressione fino alla fine dell'istruzione (o della chiamata).
                let b = testo.as_bytes();
                let mut j = i + sink.len();
                let mut prof: i32 = 0;
                while j < b.len() {
                    match b[j] {
                        b'(' | b'[' | b'{' => prof += 1,
                        b')' | b']' | b'}' => {
                            prof -= 1;
                            if prof < 0 {
                                break;
                            }
                        }
                        b';' | b'\n' if prof == 0 => break,
                        _ => {}
                    }
                    j += 1;
                }
                trovati.extend(traduzioni_senza_escape(&codice, i, j));
            }
        }
        let mut righe: Vec<usize> = trovati.into_iter().map(|p| src[..p].matches('\n').count() + 1).collect();
        righe.sort_unstable();
        righe.dedup();
        righe
    }

    #[test]
    fn la_prova_dell_escape_trova_i_casi() {
        // Il caso della stampa della chiave di recupero, su più righe.
        let c1 = "const print = () => printHtml(`<!doctype html><title>${t('a')} — X</title>\n  <p>${t('b', { d })}</p>`);\n";
        assert_eq!(html_con_traduzioni(c1), vec![1, 2]);
        let c1b = "const s = `<p>\n${tr('x')}</p>`;";
        assert_eq!(html_con_traduzioni(c1b), vec![2]);
        assert_eq!(html_con_traduzioni("x.innerHTML = t('a');"), vec![1]);
        assert_eq!(html_con_traduzioni("x.insertAdjacentHTML('beforeend', t('a'));"), vec![1]);
        assert_eq!(html_con_traduzioni("f.srcdoc = '<p>' + t('a');"), vec![1]);
        assert_eq!(html_con_traduzioni("w.document.write('<b>' + t('a'));"), vec![1]);
        assert_eq!(html_con_traduzioni("x.outerHTML = `${t('a')}`;"), vec![1]);
        // Con l'escape, o senza HTML, va bene.
        assert!(html_con_traduzioni("printHtml(`<p>${escapeHtml(t('a'))}</p>`);").is_empty());
        assert!(html_con_traduzioni("el.innerHTML = `<p>${esc(t('a'))}</p>`;").is_empty());
        assert!(html_con_traduzioni("x.innerHTML = tHtml('a');").is_empty());
        assert!(html_con_traduzioni("const s = `${t('a')}: ${n}`;").is_empty());
        assert!(html_con_traduzioni("x.innerHTML = '';\nel('p', {}, t('a'));").is_empty());
        assert!(html_con_traduzioni("// x.innerHTML = t('a')\nconst r = /`[^`]*`/g;\nconst s = `${t('a')}`;").is_empty());
    }

    #[test]
    fn nessun_testo_tradotto_senza_escape() {
        let _g = crate::registro::tests::lettura();
        let mut tpl = Vec::new();
        files(&root().join("crates/cs-web/templates"), "html", &mut tpl);
        for p in tpl {
            for (n, line) in std::fs::read_to_string(&p).unwrap().lines().enumerate() {
                for (i, _) in line.match_indices("|safe") {
                    let expr = &line[line[..i].rfind("{{").unwrap_or(0)..i];
                    let traduzione = expr.contains("|t|") || expr.contains("|t1(") || expr.contains("|t2(");
                    assert!(!traduzione, "{}:{}: testo tradotto con `|safe`", p.display(), n + 1);
                }
            }
        }
        let mut js = Vec::new();
        files(&root().join("web/src"), "js", &mut js);
        let mut errori = Vec::new();
        for p in js {
            for riga in html_con_traduzioni(&std::fs::read_to_string(&p).unwrap()) {
                errori.push(format!("{}:{riga}", p.display()));
            }
        }
        assert!(errori.is_empty(), "testo tradotto in HTML senza escape: {errori:?}");
    }
}
