//! The map: what is on it, and what the keyboard does to it.
//!
//! Every file in the project is a box with its name in it, and the connections
//! between them are lines, the way anyone would draw this on paper. This half
//! owns the *state*: which file is selected, which connection kinds are
//! switched on, what the filter is hiding. Where each box physically sits is
//! [`super::layout`]'s job, and painting it is `ui::map`'s.
//!
//! Folders are not boxes. They are not selectable, nothing connects to one,
//! and opening one does nothing: a folder is *where files are*, and the
//! heading is how the picture says so.
//!
//! Navigation is spatial: the arrow keys move to the nearest file in that
//! direction, so the graph is something you walk around rather than a list
//! that happens to be drawn as dots.
//!
//! # Division of labor
//!
//! [`super::graph`] decides *what connects to what*; this module decides
//! *what you can see and do*; [`super::layout`] decides *where it sits*. The
//! `Graph` itself is never mutated after construction; filtering happens by
//! asking [`Map::node_visible`] and [`Map::edge_visible`] at
//! draw time, so toggling an edge kind is instant and reversible.
//!
//! # Every frame is per file, never per file per edge
//!
//! A frame asks, for every file, whether anything reaches it, and draws the
//! selected file's lines. Scanning the whole edge list to answer either is
//! quadratic, and on a vault of twenty thousand notes that was two seconds a
//! keypress. So the answers are indexed once, at build time: `touching` lists
//! each file's edges, and `shown` holds the filter's verdict on each file
//! until the filter changes.
//!
//! # Coordinates
//!
//! `pos` is written by [`super::layout`] in **grid** units (one per box, not
//! one per character) with **y running upwards**, which is why `Up` calls
//! `move_towards(0.0, 1.0)`. Navigation then walks the picture exactly as it
//! is drawn.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::config::keys::Action;
use crate::map::graph::{self, Edge, EdgeKind, Graph, Node};
use crate::map::layout::{self, Link};
use crate::text::highlight::Highlighter;

/// What a keypress asked the app to do. Named for the request rather than
/// the key, since `keys::Action` is now what a key resolves to.
///
/// The view handles its own navigation but cannot open files or close itself:
/// both need `App`. Returning an intent keeps this module free of any
/// dependency on application state.
pub enum Intent {
    /// Handled internally; nothing for `App` to do.
    None,
    /// A kind of connection was turned on or off: what it is called, and
    /// which.
    Turned(&'static str, bool),
    /// Leave the map and go back to the tree.
    Close,
    /// Open this file in the editor, closing the map.
    Open(PathBuf),
    /// Read the project again and draw a fresh map of it, kept as it was
    /// being looked at (see [`Map::carry_over`]): what this is for is
    /// picking up files and links that changed on disk.
    Rebuild,
}

/// The link graph plus everything about how it is currently being looked at.
pub struct Map {
    /// Built once and never modified. All filtering is applied at read time.
    pub graph: Graph,
    /// The project folder the map is of. Nothing above it is ever walked, so
    /// this is the whole extent of the picture.
    pub(super) root: PathBuf,
    /// Laid-out position of each node, parallel to `graph.nodes`.
    pub pos: Vec<(f64, f64)>,
    /// Index of the node under the cursor. May point at something currently
    /// filtered out, which is why [`Map::selected_node`] checks
    /// visibility and [`Map::ensure_selection`] repairs it.
    pub selected: usize,
    /// Which edge kinds to draw: wikilink, link, call, reference. Indexed by
    /// [`kind_index`], and bound to the `1`-`4` keys.
    pub kinds: [bool; 4],
    /// Substring matched against each node's relative path, case-insensitively.
    /// Empty means no filtering. Changed only through
    /// [`Map::set_filter`], which keeps `shown` in step with it.
    filter: String,
    /// Whether each node passes the filter, parallel to `graph.nodes`.
    shown: Vec<bool>,
    /// The edges touching each node, as indices into `graph.edges` in edge
    /// order. What a file connects to costs that file's edges to find, not
    /// the whole graph's.
    touching: Vec<Vec<usize>>,
    /// Each file's name as drawn in its box, see [`layout::label_of`].
    pub(super) labels: Vec<String>,
    /// Each file's name as the detail strip lists it, see [`short_names`].
    short: Vec<String>,
    /// How many connections are drawn, as the title counts them. Counted
    /// when what is drawn changes rather than on every frame.
    links_drawn: usize,
    /// The folder each file sits in, as an index into `folders`.
    pub(super) folder: Vec<usize>,
    /// Every folder holding a file, in path order, without a trailing slash.
    /// The project root is `""`, so it comes first.
    pub(super) folders: Vec<String>,
}

/// Position of an edge kind in [`Map::kinds`], and in the `1`-`4` key
/// bindings. `pub` because `ui` needs it to draw the toggle row.
pub fn kind_index(kind: EdgeKind) -> usize {
    match kind {
        EdgeKind::Wikilink => 0,
        EdgeKind::Link => 1,
        EdgeKind::Call => 2,
        EdgeKind::Reference => 3,
    }
}

/// What each kind of connection is called, in the order of [`kind_index`].
const KIND_NAMES: [&str; 4] = ["wikilinks", "links", "calls", "references"];

/// What to call each file in a list of names: its name, or as much of the end
/// of its path as tells it apart from the files that share the name, so a
/// Rust project's `out:` reads `app/mod.rs ui/mod.rs` rather than `mod.rs
/// mod.rs`.
fn short_names(nodes: &[Node]) -> Vec<String> {
    let mut by_name: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, n) in nodes.iter().enumerate() {
        by_name.entry(n.name.as_str()).or_default().push(i);
    }
    nodes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let same = &by_name[n.name.as_str()];
            if same.len() == 1 {
                return n.name.clone();
            }
            let parts: Vec<&str> = n.rel.split('/').collect();
            (2..=parts.len())
                .map(|k| parts[parts.len() - k..].join("/"))
                .find(|end| {
                    same.iter().filter(|j| **j != i).all(|&j| {
                        let other = &nodes[j].rel;
                        other != end && !other.ends_with(&format!("/{end}"))
                    })
                })
                .unwrap_or_else(|| n.rel.clone())
        })
        .collect()
}

impl Map {
    /// Shorten every name to fit its box again, cut with `ellipsis`: the
    /// glyph set's, so a map drawn in ASCII has nothing else in it either.
    /// Labels are as long either way, so nothing has to be laid out again.
    pub fn label_with(&mut self, ellipsis: &str) {
        self.labels = self
            .graph
            .nodes
            .iter()
            .map(|n| layout::label_of(&n.name, ellipsis))
            .collect();
    }

    /// Build the graph and put the cursor somewhere sensible, with names cut
    /// short with `ellipsis`. Laying it out is `place`'s job, and happens per
    /// frame against the pane it has.
    ///
    /// Everything expensive happens here, synchronously; this is what
    /// opening the map costs.
    pub fn build(root: &Path, opts: &graph::Options, ellipsis: &str, hl: &Highlighter) -> Self {
        let graph = graph::build(root, opts, hl);
        let mut touching = vec![Vec::new(); graph.nodes.len()];
        for (n, e) in graph.edges.iter().enumerate() {
            touching[e.from].push(n);
            touching[e.to].push(n);
        }
        let (folder, folders) = layout::folders_of(&graph.nodes);
        let mut view = Self {
            pos: vec![(0.0, 0.0); graph.nodes.len()],
            shown: vec![true; graph.nodes.len()],
            short: short_names(&graph.nodes),
            graph,
            root: root.to_path_buf(),
            selected: 0,
            kinds: [true; 4],
            filter: String::new(),
            touching,
            labels: Vec::new(),
            links_drawn: 0,
            folder,
            folders,
        };
        view.label_with(ellipsis);
        view.recount();
        view.select_busiest();
        // `pos` is written by `place`, which only runs when a frame is drawn.
        // Seed it against a nominal pane so the arrow keys mean something if a
        // key ever arrives before the first draw; the first frame overwrites
        // this with the real geometry.
        view.place(100, 30);
        view
    }

    // ---- what is on screen ------------------------------------------------

    /// Whether a file is drawn at all.
    ///
    /// Only the bar's filter can hide one. A file that links to nothing is still
    /// part of the project; it is filed under its own heading rather than
    /// left out, because a map that quietly omits things is a map you cannot
    /// trust to tell you what is there. See [`Map::connected`].
    pub fn node_visible(&self, i: usize) -> bool {
        self.shown.get(i).copied().unwrap_or(false)
    }

    /// What the map is narrowed to, as typed. Empty when it is not.
    pub fn filter(&self) -> &str {
        &self.filter
    }

    /// A file's name as it is written in its box.
    pub fn label(&self, i: usize) -> &str {
        &self.labels[i]
    }

    /// A file's name as the detail strip lists it, see [`short_names`].
    pub fn short_name(&self, i: usize) -> &str {
        &self.short[i]
    }

    /// Look at the project the way `old` was looking at it: the same kinds
    /// of connection switched off, the same filter, and the cursor on the
    /// same file if it is still there. What `r` does after reading the
    /// project again, so a rebuilt map is the old one brought up to date
    /// rather than a fresh one.
    pub fn carry_over(&mut self, old: &Map) {
        self.kinds = old.kinds;
        self.set_filter(&old.filter);
        if let Some(rel) = old.selected_node().map(|n| &n.rel)
            && let Some(i) = self.graph.nodes.iter().position(|n| &n.rel == rel)
        {
            self.selected = i;
        }
        self.ensure_selection();
        self.recount();
    }

    /// Whether any connection reaches this file, in either direction.
    ///
    /// Depends on which edge kinds are switched on, which is the point: turn
    /// `call` off in a code project and most files move to the unconnected
    /// heading, because with calls hidden nothing does connect them.
    ///
    /// Deliberately blind to the filter. A filter narrows what you are
    /// looking at; it does not change what a file is joined to, and filing
    /// every file as unconnected the moment you type into the box would be
    /// telling you something untrue about your project.
    pub(super) fn connected(&self, i: usize) -> bool {
        self.touching[i]
            .iter()
            .any(|&e| self.kind_on(&self.graph.edges[e]))
    }

    /// Whether this edge's kind is switched on, ignoring everything else.
    pub(super) fn kind_on(&self, e: &Edge) -> bool {
        self.kinds[kind_index(e.kind)]
    }

    /// An edge is drawn only when its kind is on *and* both endpoints are
    /// visible; otherwise a filter would leave lines dangling into nothing.
    pub fn edge_visible(&self, e: &Edge) -> bool {
        self.kind_on(e) && self.node_visible(e.from) && self.node_visible(e.to)
    }

    /// Every drawn node, in index order. Also the order `Tab` steps through.
    pub fn visible_indices(&self) -> Vec<usize> {
        (0..self.graph.nodes.len())
            .filter(|i| self.shown[*i])
            .collect()
    }

    /// The node under the cursor, or `None` when the cursor is on something
    /// currently filtered out.
    pub fn selected_node(&self) -> Option<&Node> {
        let i = self.selected;
        self.node_visible(i).then(|| self.graph.nodes.get(i))?
    }

    /// The drawn edges touching a file, in edge order.
    fn edges_of(&self, i: usize) -> impl Iterator<Item = &Edge> {
        self.touching
            .get(i)
            .into_iter()
            .flatten()
            .map(|&e| &self.graph.edges[e])
            .filter(|e| self.edge_visible(e))
    }

    /// Edges touching a node, split into the ones it points at and the ones
    /// that point at it.
    pub fn connections(&self, i: usize) -> (Vec<&Edge>, Vec<&Edge>) {
        self.edges_of(i).partition(|e| e.from == i)
    }

    /// The files drawn joined to this one, each once however many edges run
    /// between them: the far ends of the lines the map draws for it.
    pub fn neighbors(&self, i: usize) -> Vec<usize> {
        let mut seen = HashSet::new();
        self.edges_of(i)
            .map(|e| if e.from == i { e.to } else { e.from })
            .filter(|other| seen.insert(*other))
            .collect()
    }

    /// Every drawn connection, with all the edges between a pair of files
    /// merged into one.
    ///
    /// Two files that share a dozen function names are one connection, not a
    /// dozen parallel lines. The lines were the tangle: the graph is keyed per
    /// symbol so that the detail strip can name them, but the picture only has
    /// to say *that* they are connected.
    pub fn links(&self) -> Vec<Link> {
        let mut seen = HashSet::new();
        self.graph
            .edges
            .iter()
            .filter(|e| self.edge_visible(e))
            .map(|e| Link {
                a: e.from.min(e.to),
                b: e.from.max(e.to),
            })
            .filter(|l| seen.insert((l.a, l.b)))
            .collect()
    }

    // ---- layout -----------------------------------------------------------

    /// Park the cursor on the first drawn node, used at build time and
    /// whenever a filter change strands it.
    fn select_first_visible(&mut self) {
        if let Some(i) = self.shown.iter().position(|s| *s) {
            self.selected = i;
        }
    }

    /// Put the cursor on the file with the most connections.
    ///
    /// Only used when the map is first opened, and only because the map draws
    /// the cursor's connections rather than everyone's: landing on whichever
    /// file happens to sort first would often mean opening on a picture with
    /// no lines in it. The busiest file is the one that says the most about
    /// how a project fits together, so it is the right thing to be looking at
    /// before you have asked for anything in particular.
    fn select_busiest(&mut self) {
        let degree = |i: usize| {
            self.touching[i]
                .iter()
                .filter(|&&e| self.kind_on(&self.graph.edges[e]))
                .count()
        };
        // The first of the busiest, so a project with no links at all opens
        // on its first file rather than its last.
        if let Some(i) = self
            .visible_indices()
            .into_iter()
            .max_by(|a, b| degree(*a).cmp(&degree(*b)).then(b.cmp(a)))
        {
            self.selected = i;
        }
    }

    /// Move to the nearest visible node in a direction.
    ///
    /// `(dx, dy)` is a unit vector. Each candidate is decomposed into distance
    /// *along* that direction and distance *across* it; anything with a
    /// non-positive `along` is behind the cursor and skipped. The score
    /// `along + across * 2.0` weights sideways displacement double, so the
    /// cursor prefers something straight ahead over something closer but well
    /// off-axis; otherwise arrow keys feel like they teleport.
    fn move_towards(&mut self, dx: f64, dy: f64) {
        let visible = self.visible_indices();
        if visible.is_empty() {
            return;
        }
        if !self.node_visible(self.selected) {
            self.selected = visible[0];
            return;
        }
        let (sx, sy) = self.pos[self.selected];
        let mut best: Option<(f64, usize)> = None;
        for i in visible {
            if i == self.selected {
                continue;
            }
            let (x, y) = self.pos[i];
            let (ox, oy) = (x - sx, y - sy);
            let along = ox * dx + oy * dy;
            if along <= 0.0 {
                continue; // behind us
            }
            let across = (ox * dy - oy * dx).abs();
            // Prefer straight ahead, then near. Weighting the sideways part
            // stops the cursor leaping across the graph to a distant node
            // that happens to be a degree off the axis.
            let score = along + across * 2.0;
            if best.is_none_or(|(b, _)| score < b) {
                best = Some((score, i));
            }
        }
        if let Some((_, i)) = best {
            self.selected = i;
        }
    }

    /// `Tab` / `Shift+Tab`: step through every visible node in index order,
    /// wrapping. The exhaustive alternative to spatial movement, for when a
    /// node is not reachable by arrow keys.
    fn cycle(&mut self, forward: bool) {
        let visible = self.visible_indices();
        if visible.is_empty() {
            return;
        }
        let at = visible.iter().position(|i| *i == self.selected);
        let next = match (at, forward) {
            (Some(p), true) => (p + 1) % visible.len(),
            (Some(p), false) => (p + visible.len() - 1) % visible.len(),
            (None, _) => 0,
        };
        self.selected = visible[next];
    }

    // ---- keys -------------------------------------------------------------

    /// Handle one keypress and say what, if anything, `App` should do.
    ///
    /// Takes what the key *meant* rather than the key: `App` resolves it, and
    /// anything the map has no binding for (every global chord, and the `/`
    /// that opens the bar) arrives as `None` and is left alone.
    pub fn on_key(&mut self, action: Option<Action>) -> Intent {
        let Some(action) = action else {
            return Intent::None;
        };
        match action {
            Action::Back => return Intent::Close,
            Action::Open => {
                if let Some(n) = self.selected_node() {
                    return Intent::Open(n.path.clone());
                }
            }
            Action::Left => self.move_towards(-1.0, 0.0),
            Action::Right => self.move_towards(1.0, 0.0),
            // Screen coordinates run downwards; the layout runs upwards.
            Action::Up => self.move_towards(0.0, 1.0),
            Action::Down => self.move_towards(0.0, -1.0),
            Action::MapNext => self.cycle(true),
            Action::MapPrevious => self.cycle(false),
            Action::MapWikilinks => return self.toggle_kind(0),
            Action::MapLinks => return self.toggle_kind(1),
            Action::MapCalls => return self.toggle_kind(2),
            Action::MapReferences => return self.toggle_kind(3),
            Action::Refresh => return Intent::Rebuild,
            _ => {}
        }
        Intent::None
    }

    /// Narrow the map to the paths containing `query`, and keep the cursor on
    /// something that is still drawn.
    ///
    /// Called by the bar. The map has no filter box of its own: filtering the
    /// map and searching the project are the same act, so they are the same
    /// field in the same place on screen, see `App::open_bar`.
    pub fn set_filter(&mut self, query: &str) {
        self.filter = query.trim().to_string();
        let wanted = self.filter.to_lowercase();
        for (shown, n) in self.shown.iter_mut().zip(&self.graph.nodes) {
            *shown = wanted.is_empty() || n.rel.to_lowercase().contains(&wanted);
        }
        self.ensure_selection();
        self.recount();
    }

    /// Turn one kind of connection on or off. No file is hidden by it (see
    /// [`Map::node_visible`]), so the cursor stays where it is.
    fn toggle_kind(&mut self, i: usize) -> Intent {
        self.kinds[i] = !self.kinds[i];
        self.recount();
        Intent::Turned(KIND_NAMES[i], self.kinds[i])
    }

    /// How many files are on the map, and how many of them the filter shows.
    pub fn count(&self) -> (usize, usize) {
        let shown = self.shown.iter().filter(|s| **s).count();
        (self.graph.nodes.len(), shown)
    }

    /// Count the connections drawn, for the title.
    fn recount(&mut self) {
        self.links_drawn = self.links().len();
    }

    /// Keep the cursor on something that is actually drawn.
    fn ensure_selection(&mut self) {
        if !self.node_visible(self.selected) {
            self.select_first_visible();
        }
    }

    /// One-line summary for the pane title.
    pub fn summary(&self) -> String {
        let (all, shown) = self.count();
        // Connections, not edges: the picture draws one line per pair of
        // files, so counting per-symbol edges here would promise lines that
        // are not there.
        let links = self.links_drawn;
        let hidden = all - shown;
        let mut out = format!("{shown}/{all} files | {links} links");
        if hidden > 0 {
            out.push_str(&format!(" | {hidden} hidden"));
        }
        if self.graph.truncated {
            out.push_str(&format!(" | the first {} of more", graph::MAX_FILES));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::testing::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    // ---- what is shown ----------------------------------------------------

    #[test]
    fn turning_off_an_edge_kind_never_takes_a_file_off_the_map() {
        let (_td, mut view) = fixture();
        let all: Vec<String> = visible_names(&view).iter().map(|s| s.to_string()).collect();
        assert!(all.iter().any(|r| r == "notes/design.md"));

        // The notes are held on only by wikilinks, so switching those off
        // leaves nothing reaching them, but they are still files in the
        // project, and the map still has to show them.
        view.kinds[kind_index(EdgeKind::Wikilink)] = false;
        assert_eq!(
            visible_names(&view),
            all,
            "what a connection kind changes is the arrangement, not the census"
        );
        assert!(
            !view.connected(
                view.graph
                    .nodes
                    .iter()
                    .position(|n| n.rel == "notes/design.md")
                    .unwrap()
            )
        );
    }

    #[test]
    fn the_filter_narrows_to_matching_paths() {
        let (_td, mut view) = fixture();
        view.set_filter("src/");
        let shown = visible_names(&view);
        assert!(shown.iter().all(|r| r.starts_with("src/")), "{shown:?}");
        assert!(!shown.is_empty());
    }

    #[test]
    fn the_summary_counts_what_is_actually_drawn() {
        let (_td, view) = fixture();
        assert!(view.summary().contains("/5 files"), "{}", view.summary());
        assert!(view.summary().starts_with("5/5"), "{}", view.summary());
    }

    #[test]
    fn connections_are_split_into_outgoing_and_incoming() {
        let (_td, view) = fixture();
        let main = view
            .graph
            .nodes
            .iter()
            .position(|n| n.rel == "src/main.py")
            .unwrap();
        let (out, incoming) = view.connections(main);
        assert!(!out.is_empty(), "main.py calls utils.load");
        assert!(incoming.is_empty(), "nothing points at main.py");
        assert!(out.iter().all(|e| e.from == main));
    }

    // ---- moving around ----------------------------------------------------

    #[test]
    fn arrows_move_to_the_nearest_file_in_that_direction() {
        let (_td, mut view) = fixture();
        // Put two nodes in known places and check the cursor goes the right way.
        view.selected = 0;
        view.pos[0] = (0.0, 0.0);
        view.pos[1] = (100.0, 0.0);
        view.pos[2] = (-100.0, 0.0);
        view.pos[3] = (0.0, 100.0);
        view.pos[4] = (0.0, -100.0);

        view.on_key(act(k(KeyCode::Right)));
        assert_eq!(view.selected, 1);
        view.selected = 0;
        view.on_key(act(k(KeyCode::Left)));
        assert_eq!(view.selected, 2);
        view.selected = 0;
        view.on_key(act(k(KeyCode::Up)));
        assert_eq!(view.selected, 3, "up is up on screen");
        view.selected = 0;
        view.on_key(act(k(KeyCode::Down)));
        assert_eq!(view.selected, 4);
    }

    #[test]
    fn moving_towards_nothing_leaves_the_cursor_alone() {
        let (_td, mut view) = fixture();
        view.selected = 0;
        view.pos = vec![
            (0.0, 0.0),
            (-50.0, 0.0),
            (-60.0, 0.0),
            (-70.0, 0.0),
            (-80.0, 0.0),
        ];
        view.on_key(act(k(KeyCode::Right)));
        assert_eq!(view.selected, 0, "everything is to the left");
    }

    #[test]
    fn tab_cycles_through_every_visible_file_and_wraps() {
        let (_td, mut view) = fixture();
        let visible = view.visible_indices();
        view.selected = visible[0];
        for _ in 0..visible.len() {
            view.on_key(act(k(KeyCode::Tab)));
        }
        assert_eq!(view.selected, visible[0], "a full lap comes back round");
    }

    #[test]
    fn the_cursor_never_sits_on_something_hidden() {
        let (_td, mut view) = fixture();
        let alone = view
            .graph
            .nodes
            .iter()
            .position(|n| n.rel == "notes/alone.md")
            .unwrap();
        view.selected = alone;

        // The filter is the only thing that can take a file off the map now.
        view.set_filter("utils");
        assert!(
            view.node_visible(view.selected),
            "the cursor should have moved to something still drawn"
        );
    }

    #[test]
    fn a_file_nothing_reaches_is_still_on_the_map() {
        let (_td, view) = fixture();
        let alone = view
            .graph
            .nodes
            .iter()
            .position(|n| n.rel == "notes/alone.md")
            .unwrap();
        assert!(
            view.node_visible(alone),
            "a file with no links is part of the project too"
        );
        assert!(!view.connected(alone), "it just has nothing pointing at it");
    }

    #[test]
    fn unconnected_files_are_filed_under_their_own_heading_last() {
        let (_td, mut view) = fixture();
        let place = view.place(120, 60);
        let headings: Vec<&str> = place.folders.iter().map(|f| f.label.as_str()).collect();

        assert_eq!(
            headings.last(),
            Some(&"unconnected"),
            "and it comes after the folders, not among them: {headings:?}"
        );
        let lonely = place
            .folders
            .last()
            .expect("there is an unconnected heading");
        assert_eq!(lonely.files, 1, "just alone.md");
        assert!(
            headings.contains(&"notes/") && headings.contains(&"src/"),
            "the folders are still there: {headings:?}"
        );
    }

    #[test]
    fn turning_a_connection_kind_off_moves_its_files_to_unconnected() {
        let (_td, mut view) = fixture();
        let before = view.place(120, 60);
        let notes = before
            .folders
            .iter()
            .find(|f| f.label == "notes/")
            .expect("design and architecture link to each other")
            .files;
        assert_eq!(notes, 2, "alone.md is already elsewhere");

        // With wikilinks hidden, nothing reaches the two notes either.
        view.toggle_kind(0);
        let after = view.place(120, 60);
        let lonely = after
            .folders
            .iter()
            .find(|f| f.label == "unconnected")
            .expect("still a heading for them");
        assert_eq!(
            lonely.files, 3,
            "the map should say which files it has nothing to tell you about"
        );
    }

    // ---- keys -------------------------------------------------------------

    #[test]
    fn escape_closes_the_graph_and_nothing_else_does() {
        let (_td, mut view) = fixture();
        assert!(matches!(view.on_key(act(k(KeyCode::Esc))), Intent::Close));
        // `m` and `q` used to close it too. One window, one way out.
        for key in [ch('m'), ch('q')] {
            let (_td, mut view) = fixture();
            assert!(!matches!(view.on_key(act(key)), Intent::Close), "{key:?}");
        }
    }

    #[test]
    fn enter_asks_for_the_selected_file_to_be_opened() {
        let (td, mut view) = fixture();
        view.selected = view.visible_indices()[0];
        let want = view.graph.nodes[view.selected].path.clone();
        match view.on_key(act(k(KeyCode::Enter))) {
            Intent::Open(p) => {
                assert_eq!(p, want);
                assert!(p.starts_with(td.path()));
            }
            _ => panic!("Enter should open the file"),
        }
    }

    #[test]
    fn the_number_keys_toggle_edge_kinds() {
        let (_td, mut view) = fixture();
        assert!(view.kinds.iter().all(|k| *k));
        view.on_key(act(ch('3')));
        assert!(!view.kinds[kind_index(EdgeKind::Call)]);
        view.on_key(act(ch('3')));
        assert!(view.kinds[kind_index(EdgeKind::Call)]);
    }

    #[test]
    fn a_filter_narrows_the_map_and_clearing_it_brings_everything_back() {
        let (_td, mut view) = fixture();
        let all = visible_names(&view).len();

        view.set_filter("src");
        assert!(visible_names(&view).iter().all(|r| r.contains("src")));
        assert!(visible_names(&view).len() < all, "something was hidden");

        view.set_filter("");
        assert_eq!(visible_names(&view).len(), all, "and comes back");
    }

    #[test]
    fn a_key_the_map_does_not_use_does_nothing_at_all() {
        let (_td, mut view) = fixture();
        // `/` is the bar's, and the bar is opened by `App` before the map is
        // ever asked, so as far as the map is concerned it means nothing.
        assert!(matches!(view.on_key(None), Intent::None));
        assert!(matches!(view.on_key(act(ch('q'))), Intent::None));
        assert!(view.filter.is_empty());
    }

    #[test]
    fn control_chords_are_ignored_rather_than_acted_on() {
        let (_td, mut view) = fixture();
        let ctrl_c = KeyEvent {
            modifiers: KeyModifiers::CONTROL,
            ..ch('c')
        };
        assert!(matches!(view.on_key(act(ctrl_c)), Intent::None));
    }

    #[test]
    fn r_asks_for_the_project_to_be_read_again() {
        // Reading it is `App`'s; what the rebuilt map keeps is tested there.
        let (_td, mut view) = fixture();
        assert!(matches!(view.on_key(act(ch('r'))), Intent::Rebuild));
    }
}
