// nome: Manoscritto A4 (per editori)
// descrizione: Formato da invio agli editori: A4, carattere a spaziatura fissa, circa 30 righe da 60 battute (la cartella editoriale), autore e pagina in testa.

#let cambio-scena() = block(above: 1em, below: 1em, width: 100%, align(center)[\#])

#let documento(titolo: "", tipo: "", metadati: (:), body) = {
  let autore = metadati.at("autore", default: none)
  // Nei metadati del PDF un autore per voce (`autori`); nelle pagine la riga `autore`.
  set document(title: titolo, author: metadati.at("autori", default: ()))
  set page(
    paper: "a4",
    margin: (x: 30mm, top: 30mm, bottom: 25mm),
    header: context {
      let n = counter(page).get().first()
      if n > 1 {
        set text(9pt)
        grid(columns: (1fr, auto), if autore != none { upper(str(autore)) + " / " + upper(titolo) } else { upper(titolo) }, str(n))
      }
    },
  )
  set text(font: "DejaVu Sans Mono", size: 10.5pt, lang: "it", hyphenate: false)
  set par(justify: false, first-line-indent: 2.5em, leading: 1.1em, spacing: 1.1em)

  // Prima la regola generica, poi quella dei capitoli: in Typst vince l'ultima.
  show heading: it => block(above: 2em, below: 1.2em, text(10.5pt, weight: "bold", it.body))
  show heading.where(level: 1): it => {
    pagebreak(weak: true)
    v(60mm)
    align(center, text(10.5pt, weight: "bold", upper(it.body)))
    v(12mm)
  }
  show strong: set text(weight: "bold")
  // Niente copertine dei capitoli o dei racconti: un manoscritto è solo testo.
  show figure.where(kind: "copertina"): none

  // Prima pagina: autore in alto, titolo al centro.
  page(header: none, {
    if autore != none { str(autore) }
    align(center + horizon, {
      text(14pt, weight: "bold", upper(titolo))
      if autore != none { v(6mm); [di #str(autore)] }
    })
  })
  body
}
