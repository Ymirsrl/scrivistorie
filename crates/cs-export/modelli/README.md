# Modelli di impaginazione

Un modello è un file Typst (`.typ`) che decide l'aspetto del documento esportato: formato della pagina, margini, caratteri, frontespizio, titoli dei capitoli, cambio di scena. Il testo arriva da Scrivistorie; il modello non lo contiene.

Il server copia questi modelli predefiniti nella cartella `modelli/` dentro la cartella dati la prima volta che parte, e poi non li sovrascrive più. Per crearne uno nuovo basta copiare un file in quella cartella, cambiargli nome e intestazione, e modificarlo: compare subito nel dialogo di esportazione, senza ricompilare né riavviare.

## Intestazione

Le prime righe di commento descrivono il modello:

```typst
// nome: Romanzo A5
// descrizione: Libro in formato A5, capitoli su pagina dispari.
```

Il nome del file senza `.typ` è la chiave usata dall'API (`template=romanzo-a5`).

## Cosa deve definire

```typst
// Separatore tra due scene.
#let cambio-scena() = ...

// Riceve titolo, tipo e campi della radice (autore, anno…) e il testo. La copertina, se c'è,
// è `metadati.copertina`: il percorso dell'immagine, da usare con `image(…)`. Gli autori sono
// `metadati.autore` (una riga: «Anna Rossi, Bruno Bianchi») e `metadati.autori` (l'elenco,
// per esempio per `set document(author: …)`).
#let documento(titolo: "", tipo: "", metadati: (:), body) = { ... }
```

Il contenuto esportato inizia con `#show: documento.with(titolo: …, tipo: …, metadati: (…))`, poi usa solo elementi standard di Typst:

- i capitoli sono `=`, le sezioni sotto `==`, e così via;
- poi paragrafi, elenchi, `#quote(block: true)[…]`, `#strong`, `#emph`, `#underline`, `#highlight`, `#strike`, `#super`, `#sub`, `#link`, `#raw`;
- `#cambio-scena()` per il cambio di scena;
- `#figure(layout(size => image("images/…", width: …, alt: …)), numbering: none, caption: […])` per le immagini: l'aspetto (spazio sopra e sotto, carattere della didascalia) si cambia con `#show figure: …` e `#show figure.caption: …`.
- `#pagebreak(weak: true)` e poi `#figure(kind: "copertina", …)` prima del titolo di un capitolo o di un racconto che ha una copertina (il campo `copertina`): l'immagine è grande quanto la pagina permette. Un modello la sistema con `#show figure.where(kind: "copertina"): …` (i modelli di libro la mettono su una pagina pari, di fronte al titolo) o la toglie con `none` (il manoscritto).

## Caratteri

Sono sempre disponibili Libertinus Serif, New Computer Modern e DejaVu Sans Mono, che sono incorporati nell'app, più i caratteri installati sul sistema. Altri caratteri (`.ttf`, `.otf`) si aggiungono mettendoli nella cartella `modelli/caratteri/`; vengono letti all'avvio del server.

I modelli sono codice Typst: Typst non può leggere altri file né accedere alla rete, quindi un modello non può fare danni fuori dal documento.
