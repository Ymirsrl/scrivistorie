// nome: Tascabile 11 × 18 cm
// descrizione: Formato tascabile (110 × 180 mm): carattere più piccolo, capitoli su pagina nuova.

#let cambio-scena() = block(above: 1.1em, below: 1.1em, width: 100%, align(center)[\* #h(0.6em) \* #h(0.6em) \*])

#let documento(titolo: "", tipo: "", metadati: (:), body) = {
  let autore = metadati.at("autore", default: none)
  // Nei metadati del PDF un autore per voce (`autori`); nelle pagine la riga `autore`.
  set document(title: titolo, author: metadati.at("autori", default: ()))
  set page(
    width: 110mm, height: 180mm,
    margin: (inside: 15mm, outside: 11mm, top: 14mm, bottom: 17mm),
    footer: context {
      let n = counter(page).get().first()
      if n > 1 { align(center, text(8pt, str(n))) }
    },
  )
  set text(font: "Libertinus Serif", size: 9.5pt, lang: "it", hyphenate: true)
  set par(justify: true, first-line-indent: 1em, leading: 0.58em, spacing: 0.58em)

  show heading: set text(weight: "regular")
  show heading.where(level: 1): it => {
    pagebreak(weak: true)
    v(18mm)
    align(center, text(14pt, weight: "regular", it.body))
    v(10mm)
  }
  show heading.where(level: 2): it => block(above: 1.6em, below: 1em, width: 100%,
    align(center, text(10.5pt, style: "italic", weight: "regular", it.body)))

  // La copertina di un capitolo o di un racconto: una pagina sua, prima del titolo.
  show figure.where(kind: "copertina"): it => align(center + horizon, it.body)

  // Copertina (il campo «copertina» della radice): una pagina a sé, fuori dalla numerazione.
  let copertina = metadati.at("copertina", default: none)
  if copertina != none {
    page(margin: 0pt, header: none, footer: none, image(copertina, width: 100%, height: 100%, fit: "contain"))
    counter(page).update(1)
  }
  page(footer: none, align(center + horizon, {
    text(18pt, titolo)
    if autore != none { v(8mm); text(10pt, str(autore)) }
  }))
  body
}
