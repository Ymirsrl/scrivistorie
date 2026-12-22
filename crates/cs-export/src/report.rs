//! The report of an export: what is worth knowing before sending the file to print or to a
//! publisher.
//!
//! - **Missing images** (all formats): in their place there is the alternative text.
//! - **Resolution** (PDF): for every raster image, the dots per inch it is printed at,
//!   measured on the page composed by Typst (they depend on the template and the size chosen).
//!   Below [`DPI_MINIMI`] the print looks grainy; below [`DPI_CONSIGLIATI`] it is acceptable
//!   for many print shops, not for all.
//! - **Template warnings** (Typst and PDF): those of the compiler, for example a font that is
//!   missing.

use std::collections::BTreeMap;

use cs_model::Block;
use serde::Serialize;

use crate::images::visit_images;
use crate::ExportDoc;

/// Recommended resolution for printing.
pub const DPI_CONSIGLIATI: f64 = 300.0;
/// Below this resolution the print looks grainy.
pub const DPI_MINIMI: f64 = 200.0;

/// A warning of the report.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Avviso {
    /// `immagine_mancante`, `risoluzione_insufficiente`, `risoluzione_bassa`, `modello`.
    pub genere: &'static str,
    /// The sentence to show.
    pub testo: String,
    /// The title of the section where it occurs, if any.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sezione: String,
    /// The pages of the PDF where it appears.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pagine: Vec<usize>,
    /// The measured resolution (for resolution warnings only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dpi: Option<u32>,
}

/// The report of an export.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Resoconto {
    /// The warnings, in the order they were produced.
    pub avvisi: Vec<Avviso>,
}

impl Resoconto {
    /// Whether there are no warnings.
    pub fn is_empty(&self) -> bool {
        self.avvisi.is_empty()
    }

    /// Merges in the warnings of another report, dropping duplicates.
    ///
    /// `other` is consumed; warnings already present in `self` are kept only once.
    pub fn extend(&mut self, other: Resoconto) {
        for a in other.avvisi {
            if !self.avvisi.contains(&a) {
                self.avvisi.push(a);
            }
        }
    }
}

/// An image put on the page: its path in the document, the page, its resolution.
#[derive(Debug, Clone, PartialEq)]
pub struct Misura {
    /// The image's path in the document.
    pub path: String,
    /// The page where it was measured.
    pub page: usize,
    /// The resolution in dots per inch.
    pub dpi: f64,
}

/// The name of an image for the warnings: caption, alt text or file name.
///
/// The first non-empty of caption, alt text and file name wins, in that order.
fn label(img: &cs_model::Image) -> String {
    let caption = cs_model::plain_text(&img.caption);
    let found = [caption.trim(), img.alt.trim(), img.name.as_deref().unwrap_or("").trim()]
        .into_iter()
        .find(|t| !t.is_empty())
        .map(str::to_owned)
        .unwrap_or_default();
    found
}

impl ExportDoc {
    /// The cover and body blocks of every section, with the section title.
    ///
    /// Yields the blocks of all sections in reading order (cover first, then body),
    /// paired with the title of the section they belong to.
    fn sections_blocks(&self) -> impl Iterator<Item = (&str, &Block)> {
        self.sections.iter().flat_map(|s| s.meta.cover.iter().chain(&s.body).map(move |b| (s.title.as_str(), b)))
    }

    /// The missing images as `(section, name)`, in reading order.
    ///
    /// The name is the caption, the alt text or the file name; if all are empty, the
    /// source path from the document is used.
    pub fn missing_images(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for (section, b) in self.sections_blocks() {
            visit_images(b, &mut |img| {
                if img.src.is_empty() {
                    let name = label(img);
                    let name = if name.is_empty() { img.source.clone().unwrap_or_default() } else { name };
                    out.push((section.to_owned(), name));
                }
            });
        }
        out
    }

    /// For every present image (by document path): the name and the first section where
    /// it appears.
    ///
    /// The result is sorted by document path; the name falls back to the last path
    /// component when the image has no caption, alt text or file name.
    pub fn image_labels(&self) -> BTreeMap<String, (String, String)> {
        let mut out = BTreeMap::new();
        for (section, b) in self.sections_blocks() {
            visit_images(b, &mut |img| {
                if !img.src.is_empty() {
                    out.entry(img.src.clone()).or_insert_with(|| {
                        let name = label(img);
                        let name = if name.is_empty() { img.src.rsplit('/').next().unwrap_or("").to_owned() } else { name };
                        (name, section.to_owned())
                    });
                }
            });
        }
        out
    }

    /// The report valid for every format: the missing images.
    ///
    /// Produces one `immagine_mancante` warning per missing image, with the section
    /// title and no page numbers.
    pub fn resoconto(&self) -> Resoconto {
        let avvisi = self
            .missing_images()
            .into_iter()
            .map(|(sezione, nome)| Avviso {
                genere: "immagine_mancante",
                testo: if nome.is_empty() {
                    cs_i18n::tr!("export-immagine-manca-suo-posto-c")
                } else {
                    cs_i18n::tr!("export-immagine-manca-suo-posto-c-2", nome = nome)
                },
                sezione,
                pagine: Vec::new(),
                dpi: None,
            })
            .collect();
        Resoconto { avvisi }
    }

    /// Warnings about resolution from what the PDF composition measured. An image that
    /// appears several times gets one warning, with its lowest resolution.
    ///
    /// Only images below [`DPI_CONSIGLIATI`] are reported; below [`DPI_MINIMI`] the
    /// warning is `risoluzione_insufficiente`, otherwise `risoluzione_bassa`. Each
    /// warning lists every page the image appears on.
    pub fn resolution_report(&self, misure: &[Misura]) -> Resoconto {
        let labels = self.image_labels();
        // percorso → (dpi più bassa, pagine)
        let mut worst: BTreeMap<&str, (f64, Vec<usize>)> = BTreeMap::new();
        let mut order: Vec<&str> = Vec::new();
        for m in misure.iter().filter(|m| m.dpi < DPI_CONSIGLIATI) {
            let e = worst.entry(m.path.as_str()).or_insert_with(|| {
                order.push(m.path.as_str());
                (f64::INFINITY, Vec::new())
            });
            e.0 = e.0.min(m.dpi);
            if !e.1.contains(&m.page) {
                e.1.push(m.page);
            }
        }
        let avvisi = order
            .into_iter()
            .map(|path| {
                let (dpi, pagine) = worst.remove(path).unwrap_or_default();
                let (nome, sezione) = labels.get(path).cloned().unwrap_or_else(|| (path.to_owned(), String::new()));
                let dpi_n = dpi.round() as u32;
                let (genere, testo) = if dpi < DPI_MINIMI {
                    (
                        "risoluzione_insufficiente",
                        cs_i18n::tr!("export-immagine-stampata-dpi-stampa-vedra", nome = nome, dpi_n = dpi_n, v2 = DPI_CONSIGLIATI as u32),
                    )
                } else {
                    (
                        "risoluzione_bassa",
                        cs_i18n::tr!("export-immagine-stampata-dpi-sotto-consigliati", nome = nome, dpi_n = dpi_n, v2 = DPI_CONSIGLIATI as u32),
                    )
                };
                Avviso { genere, testo, sezione, pagine, dpi: Some(dpi_n) }
            })
            .collect();
        Resoconto { avvisi }
    }
}

/// The Typst compiler's warnings, reported against the document.
///
/// Turns each warning string into a `modello` [`Avviso`] with no section or pages.
pub fn template_warnings(warnings: &[String]) -> Resoconto {
    Resoconto {
        avvisi: warnings
            .iter()
            .map(|w| Avviso { genere: "modello", testo: w.clone(), sezione: String::new(), pagine: Vec::new(), dpi: None })
            .collect(),
    }
}
