// nome: Trade paperback 6 × 9 in
// descrizione: Formato statunitense da libreria (152,4 × 228,6 mm), adatto alla stampa su richiesta: capitoli su pagina dispari.

#let cambio-scena() = block(above: 1.4em, below: 1.4em, width: 100%, align(center, text(1.1em)[⁂]))

#let documento(titolo: "", tipo: "", metadati: (:), body) = {
  let autore = metadati.at("autore", default: none)
  // Nei metadati del PDF un autore per voce (`autori`); nelle pagine la riga `autore`.
  set document(title: titolo, author: metadati.at("autori", default: ()))
  set page(
    width: 6in, height: 9in,
    margin: (inside: 0.875in, outside: 0.625in, top: 0.75in, bottom: 0.875in),
    header: context {
      let n = counter(page).get().first()
      if n > 2 {
        set text(8.5pt, style: "italic")
        if calc.even(n) { align(left, titolo) } else { align(right, if autore != none { str(autore) } else { titolo }) }
      }
    },
    footer: context {
      let n = counter(page).get().first()
      if n > 2 { align(center, text(9pt, str(n))) }
    },
  )
  set text(font: "Libertinus Serif", size: 11pt, lang: "it", hyphenate: true)
  set par(justify: true, first-line-indent: 1.3em, leading: 0.65em, spacing: 0.65em)

  show heading: set text(weight: "regular")
  show heading.where(level: 1): it => {
    pagebreak(weak: true, to: "odd")
    v(1.6in)
    align(center, text(20pt, weight: "regular", it.body))
    v(0.6in)
  }
  show heading.where(level: 2): it => block(above: 2em, below: 1.2em, width: 100%,
    align(center, text(13pt, weight: "regular", style: "italic", it.body)))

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
  page(header: none, footer: none, align(center + horizon, {
    text(28pt, titolo)
    if autore != none { v(14mm); text(14pt, smallcaps(str(autore))) }
  }))
  body
}
