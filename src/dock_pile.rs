//! Palettes in a window too short for them. A column whose groups no longer
//! fit above one another piles neighbours into one group of tabs, as few as
//! it takes. The artist's arrangement stays as it is and is what gets saved;
//! the pile is made from it for the room there is, and once there is room
//! again the arrangement is back. Choosing tabs, column widths, and closing,
//! opening or floating palettes while piled carry over to it. Dragging
//! palettes into another arrangement makes that the arrangement.
//!
//! A column that fits, but whose starting shares would leave a group too
//! little, is drawn with better shares the same way. Shares the artist has
//! dragged are left alone.
use super::{Docks, Palette};
use crate::ui::style::Layout;
use egui_dock::{DockState, Node, NodeIndex, Tree};

pub(super) struct Pile {
    tree: Tree<Palette>,
    /// What the tree was made for, and from.
    height: f32,
    source: Vec<Part>,
    /// Opened since, to come to the front of its group.
    wanted: Option<Palette>,
}

/// A node as far as arrangements differ: sizes and chosen tabs left out.
#[derive(Clone, PartialEq)]
enum Part {
    Nothing,
    SideBySide,
    Stacked,
    Group(Vec<Palette>),
}

/// A group's palettes, in an order that doesn't depend on its tabs'.
fn sorted(tabs: &[Palette]) -> Vec<Palette> {
    let mut tabs = tabs.to_vec();
    tabs.sort_by_key(|tab| *tab as usize);
    tabs
}

fn shape(tree: &Tree<Palette>) -> Vec<Part> {
    tree.iter()
        .map(|node| match node {
            Node::Empty => Part::Nothing,
            Node::Horizontal(_) => Part::SideBySide,
            Node::Vertical(_) => Part::Stacked,
            Node::Leaf(leaf) => Part::Group(sorted(leaf.tabs())),
        })
        .collect()
}

/// The least height a palette is of use at, with its tab; `line` is the
/// height of a button.
fn need(palette: Palette, line: f32) -> f32 {
    match palette {
        Palette::Canvas | Palette::Layers => 130.0 + 5.5 * line,
        Palette::Color => 205.0,
        Palette::Navigator => 130.0 + line,
        Palette::Timeline | Palette::History => 120.0,
        _ => 185.0,
    }
}

fn group_need(tree: &Tree<Palette>, leaf: NodeIndex, line: f32) -> f32 {
    tree[leaf].get_leaf().map_or(0.0, |leaf| {
        leaf.tabs()
            .iter()
            .map(|p| need(*p, line))
            .fold(0.0, f32::max)
    })
}

/// The groups under `node`, from the top (or left).
fn leaves(tree: &Tree<Palette>, node: NodeIndex, out: &mut Vec<NodeIndex>) {
    if tree[node].is_leaf() {
        out.push(node);
    } else if tree[node].is_parent() {
        leaves(tree, node.left(), out);
        leaves(tree, node.right(), out);
    }
}

fn all_leaves(tree: &Tree<Palette>) -> Vec<NodeIndex> {
    let mut all = Vec::new();
    if !tree.is_empty() {
        leaves(tree, NodeIndex::root(), &mut all);
    }
    all
}

/// Whether `node` is palettes above one another and nothing else.
fn is_column(tree: &Tree<Palette>, node: NodeIndex) -> bool {
    match &tree[node] {
        Node::Vertical(_) => is_column(tree, node.left()) && is_column(tree, node.right()),
        Node::Leaf(leaf) => !leaf.tabs().contains(&Palette::Canvas),
        _ => false,
    }
}

/// Every column with its height, and the splits outside columns.
fn columns(
    tree: &Tree<Palette>,
    node: NodeIndex,
    height: f32,
    found: &mut Vec<(NodeIndex, f32)>,
    splits: &mut Vec<NodeIndex>,
) {
    if is_column(tree, node) {
        found.push((node, height));
        return;
    }
    let (upper, lower) = match &tree[node] {
        Node::Horizontal(_) => (height, height),
        Node::Vertical(split) => (height * split.fraction, height * (1.0 - split.fraction)),
        _ => return,
    };
    splits.push(node);
    columns(tree, node.left(), upper, found, splits);
    columns(tree, node.right(), lower, found, splits);
}

fn active(tree: &Tree<Palette>, leaf: NodeIndex) -> Option<Palette> {
    let leaf = tree[leaf].get_leaf()?;
    leaf.tabs().get(leaf.active.0).copied()
}

/// The chosen tab of every group.
fn fronts(tree: &Tree<Palette>) -> Vec<Palette> {
    all_leaves(tree)
        .into_iter()
        .filter_map(|leaf| active(tree, leaf))
        .collect()
}

fn bring_forward(tree: &mut Tree<Palette>, palette: Palette) {
    if let Some((node, tab)) = tree.find_tab(&palette)
        && let Some(leaf) = tree[node].get_leaf_mut()
    {
        leaf.active = tab;
    }
}

/// Give each group of a column at least what it needs, changing the shares
/// no more than that takes.
fn share(tree: &mut Tree<Palette>, node: NodeIndex, height: f32, line: f32) {
    if !matches!(tree[node], Node::Vertical(_)) {
        return;
    }
    let sum = |side: NodeIndex| {
        let mut all = Vec::new();
        leaves(tree, side, &mut all);
        all.iter().map(|l| group_need(tree, *l, line)).sum::<f32>()
    };
    let (least, most) = (sum(node.left()) / height, 1.0 - sum(node.right()) / height);
    let Node::Vertical(split) = &mut tree[node] else {
        return;
    };
    if least <= most {
        split.fraction = split.fraction.clamp(least, most);
    }
    let fraction = split.fraction;
    share(tree, node.left(), height * fraction, line);
    share(tree, node.right(), height * (1.0 - fraction), line);
}

/// The shares of the splits above one another under `node`.
fn shares(tree: &Tree<Palette>, node: NodeIndex, out: &mut Vec<f32>) {
    if let Node::Vertical(split) = &tree[node] {
        out.push(split.fraction);
        shares(tree, node.left(), out);
        shares(tree, node.right(), out);
    }
}

/// Take over the shares under `node` from a tree that has the same splits.
fn follow_shares(tree: &mut Tree<Palette>, from: &Tree<Palette>, node: NodeIndex) {
    if let (Node::Vertical(to), Node::Vertical(from)) = (&mut tree[node], &from[node]) {
        to.fraction = from.fraction;
    } else {
        return;
    }
    follow_shares(tree, from, node.left());
    follow_shares(tree, from, node.right());
}

/// The shares the columns of `layout` start with.
fn starting_shares(layout: Layout) -> Vec<f32> {
    super::preset(layout)
        .main_surface()
        .iter()
        .filter_map(|node| match node {
            Node::Vertical(split) => Some(split.fraction),
            _ => None,
        })
        .collect()
}

/// Pile up the columns of `tree` that don't fit in `height`, and give those
/// still with their `starting` shares better ones where they need them. In a
/// piled group `wanted` comes to the front, or else one of `front`, or else
/// the palette that needs the most room. Returns whether anything changed.
fn pile(
    tree: &mut Tree<Palette>,
    starting: &[f32],
    height: f32,
    line: f32,
    front: &[Palette],
    wanted: Option<Palette>,
) -> bool {
    if tree.is_empty() {
        return false;
    }
    let mut found = Vec::new();
    columns(tree, NodeIndex::root(), height, &mut found, &mut Vec::new());
    let mut changed = false;
    for (root, height) in found {
        let mut own = Vec::new();
        shares(tree, root, &mut own);
        let untouched = own
            .iter()
            .all(|a| starting.iter().any(|b| (a - b).abs() < 1e-4));
        let mut piled = false;
        loop {
            let mut groups = Vec::new();
            leaves(tree, root, &mut groups);
            let needs: Vec<f32> = groups.iter().map(|l| group_need(tree, *l, line)).collect();
            if groups.len() < 2 || needs.iter().sum::<f32>() <= height {
                break;
            }
            // The neighbours that need the least go together first.
            let pair = |i: &usize| needs[*i] + needs[*i + 1];
            let Some(i) = (0..groups.len() - 1).min_by(|a, b| pair(a).total_cmp(&pair(b))) else {
                break;
            };
            let (upper, lower) = (groups[i], groups[i + 1]);
            let rank = |p: &Palette| {
                let chosen = if wanted == Some(*p) {
                    2.0
                } else if front.contains(p) {
                    1.0
                } else {
                    0.0
                };
                chosen * 10_000.0 + need(*p, line)
            };
            let first = [active(tree, upper), active(tree, lower)]
                .into_iter()
                .flatten()
                .max_by(|a, b| rank(a).total_cmp(&rank(b)));
            let tabs = tree[lower]
                .get_leaf()
                .map_or_else(Vec::new, |leaf| leaf.tabs().to_vec());
            if let Some(leaf) = tree[upper].get_leaf_mut() {
                for tab in tabs {
                    leaf.append_tab(tab);
                }
            }
            tree.remove_leaf(lower);
            if let Some(first) = first {
                bring_forward(tree, first);
            }
            piled = true;
        }
        if piled || untouched {
            share(tree, root, height, line);
            let mut now = Vec::new();
            shares(tree, root, &mut now);
            changed |= piled || now != own;
        }
    }
    changed
}

impl Docks {
    /// The tree to draw instead of the arrangement `full` in a dock `height`
    /// high, if it doesn't fit. While a button is `held` nothing moves.
    pub(super) fn piled(
        &mut self,
        layout: Layout,
        full: &Tree<Palette>,
        height: f32,
        line: f32,
        held: bool,
    ) -> Option<Tree<Palette>> {
        // Rearranged by hand at this height: the artist knows best.
        if let Some(kept) = self.kept.get(&layout) {
            if held || (kept - height).abs() < 0.5 {
                return None;
            }
            self.kept.remove(&layout);
        }
        let source = shape(full);
        let old = self.piles.get(&layout);
        match old {
            Some(old) if old.source == source && (held || (old.height - height).abs() < 0.5) => {
                return Some(old.tree.clone());
            }
            None if held => return None,
            _ => {}
        }
        let (front, wanted) =
            old.map_or_else(Default::default, |old| (fronts(&old.tree), old.wanted));
        let mut tree = full.clone();
        for palette in front.iter().copied().chain(wanted) {
            bring_forward(&mut tree, palette);
        }
        let starting = starting_shares(layout);
        if !pile(&mut tree, &starting, height, line, &front, wanted) {
            self.piles.remove(&layout);
            return None;
        }
        self.piles.insert(
            layout,
            Pile {
                tree: tree.clone(),
                height,
                source,
                wanted: None,
            },
        );
        Some(tree)
    }

    /// After drawing a pile: the arrangement `full` with what was done to
    /// the pile, which was `before` and is now in `drawn`. Floating palettes
    /// are never piled, so theirs are as drawn.
    pub(super) fn unpile(
        &mut self,
        layout: Layout,
        before: &Tree<Palette>,
        drawn: DockState<Palette>,
        mut full: Tree<Palette>,
    ) -> DockState<Palette> {
        let after = drawn.main_surface();
        if shape(before) == shape(after) {
            // Columns keep their place in the tree when piled, so the splits
            // around them are the same ones.
            let mut splits = Vec::new();
            columns(&full, NodeIndex::root(), 1.0, &mut Vec::new(), &mut splits);
            for node in splits {
                if let (
                    Node::Horizontal(to) | Node::Vertical(to),
                    Node::Horizontal(from) | Node::Vertical(from),
                ) = (&mut full[node], &after[node])
                {
                    to.fraction = from.fraction;
                }
            }
            // Dragging a divider in a column that isn't piled settles all of
            // its shares as they were shown.
            let mut found = Vec::new();
            columns(&full, NodeIndex::root(), 1.0, &mut found, &mut Vec::new());
            for (root, _) in found {
                let of = |tree: &Tree<Palette>| {
                    let (mut groups, mut own) = (Vec::new(), Vec::new());
                    leaves(tree, root, &mut groups);
                    shares(tree, root, &mut own);
                    (groups, own)
                };
                let (was, is) = (of(before), of(after));
                if was.1 != is.1 && is.0 == of(&full).0 {
                    follow_shares(&mut full, after, root);
                }
            }
        } else {
            let tabs = |tree: &Tree<Palette>| {
                all_leaves(tree)
                    .into_iter()
                    .filter_map(|l| tree[l].get_leaf())
                    .map(|leaf| sorted(leaf.tabs()))
                    .collect::<Vec<_>>()
            };
            let (old, new) = (tabs(before), tabs(after));
            let within =
                |groups: &[Vec<Palette>], p: &Palette| groups.iter().any(|g| g.contains(p));
            let stayed = |p: &Palette| within(&old, p) && within(&new, p);
            let staying = |groups: &[Vec<Palette>]| {
                groups
                    .iter()
                    .map(|g| g.iter().copied().filter(stayed).collect::<Vec<_>>())
                    .filter(|g| !g.is_empty())
                    .collect::<Vec<_>>()
            };
            // Each palette dropped into a group, with one that was there.
            let joined: Vec<(Palette, Option<Palette>)> = new
                .iter()
                .flat_map(|group| {
                    let beside = group.iter().copied().find(stayed);
                    group.iter().map(move |p| (*p, beside))
                })
                .filter(|(p, _)| !within(&old, p))
                .collect();
            if staying(&old) != staying(&new) || joined.iter().any(|(_, b)| b.is_none()) {
                if let Some(pile) = self.piles.remove(&layout) {
                    self.kept.insert(layout, pile.height);
                }
                return drawn;
            }
            for palette in old.iter().flatten().filter(|p| !within(&new, p)) {
                if let Some(at) = full.find_tab(palette) {
                    full.remove_tab(at);
                }
            }
            for (palette, beside) in joined {
                if let Some((node, _)) = beside.and_then(|b| full.find_tab(&b))
                    && let Some(leaf) = full[node].get_leaf_mut()
                {
                    leaf.append_tab(palette);
                }
            }
        }
        for palette in fronts(after) {
            bring_forward(&mut full, palette);
        }
        if let Some(pile) = self.piles.get_mut(&layout) {
            pile.tree = after.clone();
        }
        let mut state = drawn;
        *state.main_surface_mut() = full;
        state
    }

    /// Whether a docked palette is at the front of its group in the pile;
    /// None if `layout` isn't piled or the palette isn't in it.
    pub(super) fn front_of_pile(&self, layout: Layout, palette: Palette) -> Option<bool> {
        let tree = &self.piles.get(&layout)?.tree;
        let (node, _) = tree.find_tab(&palette)?;
        Some(active(tree, node) == Some(palette))
    }

    /// A palette was opened or chosen: it comes to the front of the pile.
    pub(super) fn show_in_pile(&mut self, layout: Layout, palette: Palette) {
        if let Some(pile) = self.piles.get_mut(&layout) {
            pile.wanted = Some(palette);
            bring_forward(&mut pile.tree, palette);
        }
    }

    /// Forget the pile: the arrangement was replaced as a whole.
    pub(super) fn drop_pile(&mut self, layout: Layout) {
        self.piles.remove(&layout);
        self.kept.remove(&layout);
    }
}

#[cfg(test)]
mod tests {
    use super::super::preset;
    use super::*;
    use Palette::*;

    const LINE: f32 = 30.0;

    fn groups(tree: &Tree<Palette>) -> Vec<Vec<Palette>> {
        all_leaves(tree)
            .into_iter()
            .map(|l| tree[l].get_leaf().unwrap().tabs().to_vec())
            .collect()
    }

    /// Atelier's dock, drawn at `height` with `edit` done to what is drawn.
    /// Returns the groups that were shown.
    fn frame(
        docks: &mut Docks,
        full: &mut DockState<Palette>,
        height: f32,
        edit: impl FnOnce(&mut DockState<Palette>),
    ) -> Vec<Vec<Palette>> {
        let layout = Layout::Atelier;
        let Some(tree) = docks.piled(layout, full.main_surface(), height, LINE, false) else {
            let shown = groups(full.main_surface());
            edit(full);
            return shown;
        };
        let mut drawn = full.clone();
        *drawn.main_surface_mut() = tree.clone();
        edit(&mut drawn);
        *full = docks.unpile(layout, &tree, drawn, full.main_surface().clone());
        groups(&tree)
    }

    /// The groups to the right of the canvas.
    fn right(groups: Vec<Vec<Palette>>) -> Vec<Vec<Palette>> {
        let canvas = groups.iter().position(|g| g.contains(&Canvas)).unwrap();
        groups[canvas + 1..].to_vec()
    }

    #[test]
    fn a_column_piles_only_as_much_as_it_must_and_comes_back() {
        let mut docks = Docks::default();
        let mut full = preset(Layout::Atelier);
        let start = groups(full.main_surface());
        assert_eq!(frame(&mut docks, &mut full, 900.0, |_| ()), start);
        let shown = frame(&mut docks, &mut full, 600.0, |_| ());
        assert_eq!(
            right(shown),
            [vec![Navigator, Color], vec![Layers, LayerProperty]]
        );
        let shown = frame(&mut docks, &mut full, 450.0, |_| ());
        assert!(shown.contains(&vec![Brushes]), "the left column fits");
        assert_eq!(right(shown), [[Navigator, Color, Layers, LayerProperty]]);
        assert_eq!(docks.front_of_pile(Layout::Atelier, Layers), Some(true));
        // The arrangement itself never changed, and is back with the room.
        assert_eq!(groups(full.main_surface()), start);
        assert_eq!(frame(&mut docks, &mut full, 900.0, |_| ()), start);
        assert_eq!(docks.front_of_pile(Layout::Atelier, Layers), None);
    }

    #[test]
    fn piled_groups_get_the_room_they_need() {
        let mut tree = preset(Layout::Atelier).main_surface().clone();
        assert!(pile(&mut tree, &[], 600.0, LINE, &[], None));
        let mut found = Vec::new();
        columns(&tree, NodeIndex::root(), 600.0, &mut found, &mut Vec::new());
        let (root, height) = found.pop().unwrap();
        let Node::Vertical(split) = &tree[root] else {
            panic!("two groups on the right");
        };
        let upper = split.fraction * height;
        assert!(upper >= group_need(&tree, root.left(), LINE) - 0.1);
        assert!(height - upper >= group_need(&tree, root.right(), LINE) - 0.1);
    }

    #[test]
    fn starting_shares_adjust_to_the_height_and_dragged_ones_stay() {
        let layout = Layout::Atelier;
        let mut docks = Docks::default();
        let mut full = preset(layout);
        let least = |tree: &Tree<Palette>, height: f32| {
            let mut found = Vec::new();
            columns(tree, NodeIndex::root(), height, &mut found, &mut Vec::new());
            let (root, _) = *found.last().unwrap();
            let Node::Vertical(outer) = &tree[root] else {
                panic!("stacked groups");
            };
            let Node::Vertical(inner) = &tree[root.right()] else {
                panic!("three groups");
            };
            (1.0 - outer.fraction) * (1.0 - inner.fraction) * height
        };
        // All three fit in 700, but not with the shares they start with.
        let wanted = need(Layers, LINE);
        assert!(least(full.main_surface(), 700.0) < wanted);
        let tree = docks
            .piled(layout, full.main_surface(), 700.0, LINE, false)
            .unwrap();
        assert!(least(&tree, 700.0) >= wanted - 0.1);
        // A divider dragged now is where the artist wants it, for good.
        let mut dragged = None;
        frame(&mut docks, &mut full, 700.0, |drawn| {
            let tree = drawn.main_surface_mut();
            let (mut node, _) = tree.find_tab(&Navigator).unwrap();
            node = node.parent().unwrap();
            let Node::Vertical(split) = &mut tree[node] else {
                panic!("above color");
            };
            split.fraction = 0.5;
            dragged = Some(node);
        });
        let shown = |tree: &Tree<Palette>| match &tree[dragged.unwrap()] {
            Node::Vertical(split) => split.fraction,
            _ => panic!("still split"),
        };
        assert_eq!(shown(full.main_surface()), 0.5);
        for height in [700.0, 720.0, 1000.0] {
            assert!(
                docks
                    .piled(layout, full.main_surface(), height, LINE, false)
                    .is_none_or(|tree| shown(&tree) == 0.5),
                "{height}"
            );
        }
    }

    #[test]
    fn tabs_widths_closing_and_floating_in_a_pile_reach_the_arrangement() {
        let mut docks = Docks::default();
        let mut full = preset(Layout::Atelier);
        let count = full.iter_all_tabs().count();
        frame(&mut docks, &mut full, 450.0, |drawn| {
            let tree = drawn.main_surface_mut();
            bring_forward(tree, LayerProperty);
            let Node::Horizontal(split) = &mut tree[NodeIndex::root()] else {
                panic!("columns at the root");
            };
            split.fraction = 0.123;
        });
        assert!(fronts(full.main_surface()).contains(&LayerProperty));
        assert!(matches!(
            &full.main_surface()[NodeIndex::root()],
            Node::Horizontal(split) if split.fraction == 0.123
        ));
        // Closing one and floating another leaves the rest in their groups.
        frame(&mut docks, &mut full, 450.0, |drawn| {
            for palette in [Navigator, Color] {
                let at = drawn.find_tab(&palette).unwrap();
                drawn.remove_tab(at);
            }
            drawn.add_window(vec![Color]);
        });
        assert!(full.find_tab(&Navigator).is_none());
        assert!(full.find_tab(&Color).is_some());
        assert!(full.find_main_surface_tab(&Color).is_none());
        let shown = frame(&mut docks, &mut full, 450.0, |_| ());
        assert_eq!(right(shown), [[Layers, LayerProperty]]);
        assert_eq!(full.iter_all_tabs().count(), count - 1);
    }

    #[test]
    fn an_arrangement_made_by_hand_in_a_short_window_stays() {
        let mut docks = Docks::default();
        let mut full = preset(Layout::Atelier);
        frame(&mut docks, &mut full, 450.0, |drawn| {
            let tree = drawn.main_surface_mut();
            let at = tree.find_tab(&Layers).unwrap();
            tree.remove_tab(at);
            let (node, _) = tree.find_tab(&Color).unwrap();
            tree.split_below(node, 0.5, vec![Layers]);
        });
        let made = groups(full.main_surface());
        assert!(made.contains(&vec![Layers]));
        assert_eq!(frame(&mut docks, &mut full, 450.0, |_| ()), made);
        // Another height is judged afresh.
        assert_ne!(frame(&mut docks, &mut full, 440.0, |_| ()), made);
        assert_eq!(frame(&mut docks, &mut full, 900.0, |_| ()), made);
    }

    #[test]
    fn a_palette_opened_while_piled_comes_to_the_front() {
        let mut docks = Docks::default();
        let layout = Layout::Atelier;
        let mut full = preset(layout);
        frame(&mut docks, &mut full, 450.0, |_| ());
        docks.show_in_pile(layout, Color);
        assert_eq!(docks.front_of_pile(layout, Color), Some(true));
        // Also when the pile has to be made again.
        frame(&mut docks, &mut full, 440.0, |_| ());
        assert_eq!(docks.front_of_pile(layout, Color), Some(true));
    }
}
