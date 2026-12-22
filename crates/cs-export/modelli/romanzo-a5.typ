// nome: Romanzo A5
// descrizione: Libro in formato A5 (148 × 210 mm): frontespizio, capitoli su pagina dispari, testo giustificato con rientri.

#let cambio-scena() = block(above: 1.3em, below: 1.3em, width: 100%, align(center, text(1.1em)[⁂]))

#let documento(titolo: "", tipo: "", metadati: (:), body) = {
  let autore = metadati.at("autore", default: none)
  // Nei metadati del PDF un autore per voce (`autori`); nelle pagine la riga `autore`.
  set document(title: titolo, author: metadati.at("autori", default: ()))
  set page(
    paper: "a5",
    margin: (inside: 22mm, outside: 16mm, top: 20mm, bottom: 24mm),
    footer: context {
      let n = counter(page).get().first()
      if n > 2 { align(center, text(9pt, str(n))) }
    },
  )
  set text(font: "Libertinus Serif", size: 10.5pt, lang: "it", hyphenate: true)
  set par(justify: true, first-line-indent: 1.2em, leading: 0.62em, spacing: 0.62em)

  show heading.where(level: 1): it => {
    pagebreak(weak: true, to: "odd")
    v(30mm)
    align(center, text(18pt, weight: "regular", it.body))
    v(16mm)
  }
  show heading.where(level: 2): it => block(above: 2em, below: 1.2em, width: 100%,
    align(center, text(12pt, weight: "regular", style: "italic", it.body)))
  show heading.where(level: 3): it => block(above: 1.6em, below: 0.9em,
    text(10.5pt, weight: "bold", it.body))
  show quote.where(block: true): set pad(x: 1.5em)

  // La copertina di un capitolo o di un racconto: su una pagina pari, di fronte al titolo.
  show figure.where(kind: "copertina"): it => {
    pagebreak(weak: true, to: "even")
    align(center + horizon, it.body)
  }

  // Copertina (il campo «copertina» della radice): una pagina a sé, fuori dalla numerazione.
  let copertina = metadati.at("copertina", default: none)
  if copertina != none {
    page(margin: 0pt, header: none, footer: none, image(copertina, width: 100%, height: 100%, fit: "contain"))
    counter(page).update(1)
  }
  // Frontespizio
  page(footer: none, align(center + horizon, {
    if autore != none { text(12pt, smallcaps(str(autore))); v(12mm) }
    text(24pt, titolo)
  }))
  body
}
