//! Import of Markdown file folders.
//!
//! The crate starts from a list of files with their relative paths (what the browser reports
//! when a folder is chosen) and produces a [`Plan`]: the tree of objects to create, with
//! title, fields and text already converted into Scrivistorie blocks, plus a [`Report`] of
//! what had no equivalent. The plan never touches anything on disk — writing it is the job of
//! `cs-core`; `cs-web` also uses the crate for the import preview (see [`guess()`], [`FieldGuess`]
//! and [`Node::preview`]).
//!
//! Inside the workspace the crate depends on `cs-model` (for [`Block`] and [`Uuid`]) and `cs-schema` (to
//! recognize the dates), and
//! its only consumer is `cs-web`, which uses it for the import preview and the import handler
//! of the HTTP API: the plan is passed on to `cs-core` for the actual creation. The private
//! modules `markdown`, `tree`, `yaml` and `grid` implement the conversion; their public
//! functions are re-exported here.
//!
//! Recognized conventions (SiYuan, Obsidian and similar tools):
//! - a folder is an object, and the files and subfolders inside it are its children;
//! - `Name.md` next to the folder `Name/` is the text of that object;
//! - `index.md`, `README.md` or `_index.md` inside a folder are its text;
//! - the YAML front matter (`---`) becomes fields; `title` sets the title, `alias`/`aliases`
//!   the aliases;
//! - without `title`, the title is the first `#` of the text, otherwise the file name; a
//!   leading `#` equal to the title is not repeated in the text;
//! - siblings are in natural name order ("2" before "10");
//! - hidden folders and files, `assets/` and `attachments/` are ignored.

mod grid;
mod guess;
mod markdown;
mod tree;
mod yaml;

use std::collections::BTreeMap;

use cs_model::{Block, Uuid};
use serde::Serialize;
use serde_json::Value;

pub use markdown::{convert, percent_decode, NoLinks, Resolver};
pub use guess::{guess, FieldGuess};
pub use tree::{plan, visit_images};

/// One file to import: the relative path (with `/`) and its content.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
pub struct SourceFile {
    /// Path of the file as the browser gives it, starting from the chosen folder itself
    /// (`Book/Chapter 1.md`). Without that first folder it becomes the [`Node::key`].
    pub path: String,
    /// The full text of the file (not used for files that are not Markdown).
    pub text: String,
}

/// Whether some file is nested deeper than [`cs_model::PROFONDITA_MASSIMA`] levels (folders and
/// file together): the import must be refused before building the tree, which is recursive
/// (F8, 14 dicembre 2026).
pub fn too_deep(files: &[SourceFile]) -> bool {
    files.iter().any(|f| f.path.split(['/', '\\']).filter(|s| !s.is_empty()).count() > cs_model::PROFONDITA_MASSIMA)
}

/// A node of the import tree: one folder or file to create.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// Path relative to the imported folder ("Best of/Clima.md", "Best of"): identifies the
    /// node in the preview and in the user's exclusions.
    pub key: String,
    /// Id chosen in advance, so that the links between imported files can point at it before
    /// the objects are actually created.
    pub id: Uuid,
    /// The title of the object, from `title`, the first `#` or the file name; folders use
    /// their name.
    pub title: String,
    /// `true` for a folder (even if it has a companion file with its text).
    pub is_folder: bool,
    /// The YAML fields of the front matter, keyed by field key.
    pub fields: BTreeMap<String, Value>,
    /// Converted text; `None` for a folder without a text file.
    pub body: Option<Vec<Block>>,
    /// The children of this node (the objects inside a folder).
    pub children: Vec<Node>,
    /// The type, when chosen here (the pieces of a split file); `None`: the type of the
    /// folders or of the files chosen in the import.
    pub type_key: Option<String>,
    /// When the title came from the first `#` (no `title` in the front matter): that heading,
    /// taken out of the text, and the name the file would have otherwise. Splitting at level 1
    /// puts the heading back as a break and gives the file that name (6 dicembre 2026).
    pub title_heading: Option<(Block, String)>,
}

impl Node {
    /// Total number of nodes in this subtree, the node itself included.
    pub fn count(&self) -> usize {
        1 + self.children.iter().map(Node::count).sum::<usize>()
    }

    /// Removes the listed fields from the whole subtree, the node and its children included.
    ///
    /// The excluded fields are dropped from the fields map wherever they appear; the body and
    /// the tree structure are left untouched.
    pub fn drop_fields(&mut self, names: &[String]) {
        self.fields.retain(|k, _| !names.contains(k));
        self.children.iter_mut().for_each(|c| c.drop_fields(names));
    }

    /// Divides the text of this node and of every node below at `marker` (6 dicembre 2026):
    /// the pieces become children of type `piece_type`, before the children already there;
    /// the text before the first break stays. A heading piece takes the heading's text as its
    /// title, a scene piece `scene_title(n)` (from 1). At level 1, a first `#` equal to the
    /// node's title is not a break: it is the file's title already.
    pub fn split(&mut self, marker: cs_model::Marker, piece_type: &str, scene_title: &dyn Fn(usize) -> String) {
        for c in &mut self.children {
            c.split(marker, piece_type, scene_title);
        }
        if self.body.is_none() {
            return;
        }
        // Il titolo veniva dal primo `#`: dividendo ai titoli 1 è il primo capitolo, non il titolo.
        if matches!(marker, cs_model::Marker::Heading(1)) {
            if let Some((heading, name)) = self.title_heading.take() {
                self.body.get_or_insert_with(Vec::new).insert(0, heading);
                self.title = name;
            }
        }
        let Some(body) = self.body.as_ref() else { return };
        let title_first = matches!(marker, cs_model::Marker::Heading(1))
            && body.first().is_some_and(|b| match &b.kind {
                cs_model::BlockKind::Heading { level: 1, content } => cs_model::plain_text(content).trim() == self.title.trim(),
                _ => false,
            });
        let skip = usize::from(title_first);
        let Some(split) = cs_model::split_body(&body[skip..], marker) else { return };
        let mut before = body[..skip].to_vec();
        before.extend(split.before);
        let pieces = split.pieces.into_iter().enumerate().map(|(i, p)| Node {
            key: format!("{}#{}", self.key, i + 1),
            id: cs_model::new_id(),
            title: p.title.filter(|t| !t.is_empty()).unwrap_or_else(|| scene_title(i + 1)),
            is_folder: false,
            fields: BTreeMap::new(),
            body: Some(p.blocks),
            children: Vec::new(),
            type_key: Some(piece_type.to_owned()),
            title_heading: None,
        });
        self.children.splice(0..0, pieces);
        self.body = Some(before);
    }

    /// Removes the nodes whose keys are in `exclude`, each with its whole subtree.
    ///
    /// Only direct children are checked at every level, and the comparison is on the key, so
    /// the excluded list must use the same relative paths as the keys.
    pub fn prune(&mut self, exclude: &[String]) {
        self.children.retain(|c| !exclude.contains(&c.key));
        self.children.iter_mut().for_each(|c| c.prune(exclude));
    }
}

/// What was found in the folder and how it was treated.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Report {
    /// Markdown files read.
    pub notes: usize,
    /// Folders (with or without a text file).
    pub folders: usize,
    /// Non-Markdown files, ignored (only the first ones, to show them).
    pub skipped: Vec<String>,
    /// Total number of ignored non-Markdown files, skipped included.
    pub skipped_count: usize,
    /// Tables imported (as table blocks; grid tables with multi-paragraph cells become the
    /// paragraphs of their cells instead).
    pub tables: usize,
    /// Code blocks converted into paragraphs with the code format.
    pub code_blocks: usize,
    /// Empty or never-closed code fences, removed (in lines).
    pub fences_repaired: usize,
    /// Blocks of indented lines (CommonMark code) treated as prose.
    pub indented_as_text: usize,
    /// Images found (those inside a heading or a cell leave only their alternative text).
    pub images: usize,
    /// Of those, the ones with a web address (they are not downloaded: they stay unresolved).
    pub images_remote: usize,
    /// HTML blocks reduced to their text.
    pub html_blocks: usize,
    /// Links between imported files turned into references (`[[…]]` or a link to a `.md`).
    pub links_resolved: usize,
    /// `[[…]]` that match no imported file: they stay as text.
    pub links_unresolved: usize,
    /// Fields found in the YAML front matters, with how many files have them (title excluded).
    pub fields: BTreeMap<String, usize>,
    /// For every field, the most likely kind (to propose a schema field).
    pub field_guess: BTreeMap<String, FieldGuess>,
}

impl Report {
    /// Adds the counters of another report to this one, leaving alone the files, the folders,
    /// the skipped files, the fields and the field guesses.
    ///
    /// Used when converting the pieces of a document separately (for example grid-table cells),
    /// so that the grand total is right. Never panics; the operation does not fail.
    pub(crate) fn add(&mut self, other: &Report) {
        self.tables += other.tables;
        self.code_blocks += other.code_blocks;
        self.images += other.images;
        self.images_remote += other.images_remote;
        self.fences_repaired += other.fences_repaired;
        self.indented_as_text += other.indented_as_text;
        self.html_blocks += other.html_blocks;
        self.links_resolved += other.links_resolved;
        self.links_unresolved += other.links_unresolved;
    }
}

/// The result of the analysis: the root folder as a node, and the report.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// The chosen folder: its name is the title, its children are the content.
    pub root: Node,
    /// What was found and how it was treated during the analysis.
    pub report: Report,
    /// The image files quoted by the texts, with the full path as in the loaded files (chosen
    /// folder included). The browser sends them after the analysis; in the blocks the path is
    /// in `source`.
    pub images: std::collections::BTreeSet<String>,
}

/// An entry of the preview (without the text).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PreviewNode {
    /// The key of the node, as in [`Node::key`].
    pub key: String,
    /// The title of the node, as in [`Node::title`].
    pub title: String,
    /// Whether the node is a folder.
    pub is_folder: bool,
    /// Words of the text, to give an idea of the size.
    pub words: usize,
    /// The previews of the children.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<PreviewNode>,
}

impl Node {
    /// The preview of this node, without the body text.
    ///
    /// Returns a [`PreviewNode`] whose `words` is the plain-text word count of the whole body
    /// (computed on the rendered text of every block), and whose `children` are the recursive
    /// previews of the children. The body itself is not copied.
    pub fn preview(&self) -> PreviewNode {
        let words = self
            .body
            .iter()
            .flatten()
            .map(|b| {
                let mut n = 0;
                b.walk(&mut |_, c| {
                    n += cs_model::plain_text(c.unwrap_or_default()).split_whitespace().count()
                });
                n
            })
            .sum();
        PreviewNode {
            key: self.key.clone(),
            title: self.title.clone(),
            is_folder: self.is_folder,
            words,
            children: self.children.iter().map(Node::preview).collect(),
        }
    }
}

#[cfg(test)]
mod tests;
