//! Tiling mode: each tab holds a binary tree of splits whose leaves are
//! window ids. Preset layouts rebuild the tree from the panes' order.

use std::collections::HashSet;

use ratatui::layout::Rect;

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Leaf(usize),
    /// `side`: the two halves sit side by side (else stacked); `ratio` is
    /// the first half's share.
    Split {
        side: bool,
        ratio: f32,
        a: Box<Node>,
        b: Box<Node>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

pub const LAYOUTS: [&str; 5] = ["Tall", "Wide", "Grid", "Columns", "Rows"];

/// The line between the two halves of a split, for resizing with the mouse.
pub struct Divider {
    pub path: Vec<bool>, // false = a, true = b, from the root to the split
    pub hit: Rect,       // the two border lines that meet there
    pub area: Rect,      // the split's whole area
    pub side: bool,
}

fn cut(r: Rect, side: bool, ratio: f32) -> (Rect, Rect) {
    let len = if side { r.width } else { r.height };
    let first = ((len as f32 * ratio).round() as u16)
        .min(len.saturating_sub(1))
        .max(len.min(1));
    if side {
        (
            Rect { width: first, ..r },
            Rect {
                x: r.x + first,
                width: len - first,
                ..r
            },
        )
    } else {
        (
            Rect { height: first, ..r },
            Rect {
                y: r.y + first,
                height: len - first,
                ..r
            },
        )
    }
}

impl Node {
    pub fn leaves(&self) -> Vec<usize> {
        let mut out = Vec::new();
        self.collect(&mut out);
        out
    }

    fn collect(&self, out: &mut Vec<usize>) {
        match self {
            Node::Leaf(id) => out.push(*id),
            Node::Split { a, b, .. } => {
                a.collect(out);
                b.collect(out);
            }
        }
    }

    fn count(&self) -> usize {
        match self {
            Node::Leaf(_) => 1,
            Node::Split { a, b, .. } => a.count() + b.count(),
        }
    }

    pub fn contains(&self, id: usize) -> bool {
        match self {
            Node::Leaf(x) => *x == id,
            Node::Split { a, b, .. } => a.contains(id) || b.contains(id),
        }
    }

    /// Split the pane `at` in two, with `id` in the second half.
    pub fn split(&mut self, at: usize, id: usize, side: bool) -> bool {
        match self {
            Node::Leaf(x) if *x == at => {
                *self = Node::Split {
                    side,
                    ratio: 0.5,
                    a: Box::new(Node::Leaf(at)),
                    b: Box::new(Node::Leaf(id)),
                };
                true
            }
            Node::Leaf(_) => false,
            Node::Split { a, b, .. } => a.split(at, id, side) || b.split(at, id, side),
        }
    }

    /// Pane rects inside `r`, and the dividers between them.
    pub fn layout(
        &self,
        r: Rect,
        panes: &mut Vec<(usize, Rect)>,
        divs: &mut Vec<Divider>,
        path: &mut Vec<bool>,
    ) {
        match self {
            Node::Leaf(id) => panes.push((*id, r)),
            Node::Split { side, ratio, a, b } => {
                let (ra, rb) = cut(r, *side, *ratio);
                let hit = if *side {
                    Rect::new(rb.x.saturating_sub(1), r.y, 2, r.height)
                } else {
                    Rect::new(r.x, rb.y.saturating_sub(1), r.width, 2)
                };
                divs.push(Divider {
                    path: path.clone(),
                    hit,
                    area: r,
                    side: *side,
                });
                path.push(false);
                a.layout(ra, panes, divs, path);
                path.pop();
                path.push(true);
                b.layout(rb, panes, divs, path);
                path.pop();
            }
        }
    }

    pub fn at_path(&mut self, path: &[bool]) -> Option<&mut Node> {
        match (path.split_first(), self) {
            (None, n) => Some(n),
            (Some((&second, rest)), Node::Split { a, b, .. }) => {
                (if second { b } else { a }).at_path(rest)
            }
            _ => None,
        }
    }

    /// Move the nearest divider of the given orientation around pane `id`.
    pub fn nudge(&mut self, id: usize, side: bool, delta: f32) -> bool {
        let Node::Split {
            side: s,
            ratio,
            a,
            b,
        } = self
        else {
            return false;
        };
        let child = if a.contains(id) {
            a
        } else if b.contains(id) {
            b
        } else {
            return false;
        };
        if child.nudge(id, side, delta) {
            return true;
        }
        if *s == side {
            *ratio = (*ratio + delta).clamp(0.1, 0.9);
            return true;
        }
        false
    }

    /// Give every pane the same share.
    pub fn even(&mut self) {
        if let Node::Split { ratio, a, b, .. } = self {
            *ratio = a.count() as f32 / (a.count() + b.count()) as f32;
            a.even();
            b.even();
        }
    }

    pub fn swap(&mut self, x: usize, y: usize) {
        match self {
            Node::Leaf(id) if *id == x => *id = y,
            Node::Leaf(id) if *id == y => *id = x,
            Node::Leaf(_) => {}
            Node::Split { a, b, .. } => {
                a.swap(x, y);
                b.swap(x, y);
            }
        }
    }
}

/// The tree without pane `id`; its sibling takes its place.
pub fn remove(node: Node, id: usize) -> Option<Node> {
    match node {
        Node::Leaf(x) => (x != id).then_some(Node::Leaf(x)),
        Node::Split { side, ratio, a, b } => match (remove(*a, id), remove(*b, id)) {
            (Some(a), Some(b)) => Some(Node::Split {
                side,
                ratio,
                a: Box::new(a),
                b: Box::new(b),
            }),
            (one, other) => one.or(other),
        },
    }
}

/// Nodes in a row (`side`) or a column, all the same size.
fn chain(mut nodes: Vec<Node>, side: bool) -> Option<Node> {
    if nodes.len() <= 1 {
        return nodes.pop();
    }
    let n = nodes.len();
    let first = nodes.remove(0);
    Some(Node::Split {
        side,
        ratio: 1.0 / n as f32,
        a: Box::new(first),
        b: Box::new(chain(nodes, side)?),
    })
}

/// Build preset layout `kind` (an index into [`LAYOUTS`]) for these panes;
/// the first one is the main pane.
pub fn preset(kind: usize, ids: &[usize]) -> Option<Node> {
    let leaves = |ids: &[usize]| ids.iter().map(|&i| Node::Leaf(i)).collect::<Vec<_>>();
    let (&main, rest) = ids.split_first()?;
    if rest.is_empty() {
        return Some(Node::Leaf(main));
    }
    match kind % LAYOUTS.len() {
        0 | 1 => {
            let side = kind.is_multiple_of(LAYOUTS.len());
            let stack = chain(leaves(rest), !side)?;
            Some(Node::Split {
                side,
                ratio: 0.6,
                a: Box::new(Node::Leaf(main)),
                b: Box::new(stack),
            })
        }
        2 => {
            let cols = (ids.len() as f32).sqrt().ceil() as usize;
            let rows = ids
                .chunks(cols)
                .filter_map(|row| chain(leaves(row), true))
                .collect();
            chain(rows, false)
        }
        3 => chain(leaves(ids), true),
        _ => chain(leaves(ids), false),
    }
}

/// The closest pane in direction `dir` from pane `from`.
pub fn neighbour(panes: &[(usize, Rect)], from: usize, dir: Dir) -> Option<usize> {
    let r = panes.iter().find(|(id, _)| *id == from)?.1;
    let overlap = |a0: u16, a1: u16, b0: u16, b1: u16| a1.min(b1) as i32 - a0.max(b0) as i32;
    let centre = |o: Rect, horizontal: bool| {
        if horizontal {
            ((o.y + o.height / 2) as i32 - (r.y + r.height / 2) as i32).abs()
        } else {
            ((o.x + o.width / 2) as i32 - (r.x + r.width / 2) as i32).abs()
        }
    };
    panes
        .iter()
        .filter(|(id, _)| *id != from)
        .filter_map(|&(id, o)| {
            let (gap, shared, horizontal) = match dir {
                Dir::Left => (
                    r.x as i32 - o.right() as i32,
                    overlap(r.y, r.bottom(), o.y, o.bottom()),
                    true,
                ),
                Dir::Right => (
                    o.x as i32 - r.right() as i32,
                    overlap(r.y, r.bottom(), o.y, o.bottom()),
                    true,
                ),
                Dir::Up => (
                    r.y as i32 - o.bottom() as i32,
                    overlap(r.x, r.right(), o.x, o.right()),
                    false,
                ),
                Dir::Down => (
                    o.y as i32 - r.bottom() as i32,
                    overlap(r.x, r.right(), o.x, o.right()),
                    false,
                ),
            };
            (gap >= 0 && shared > 0).then_some(((gap, centre(o, horizontal)), id))
        })
        .min_by_key(|&(key, _)| key)
        .map(|(_, id)| id)
}

/// One tab of tiling mode.
pub struct Tab {
    pub root: Option<Node>,
    pub focus: Option<usize>,
    pub zoom: bool,
    /// The preset in use; None once the tree was shaped by hand.
    pub layout: Option<usize>,
}

impl Default for Tab {
    fn default() -> Self {
        Tab {
            root: None,
            focus: None,
            zoom: false,
            layout: Some(crate::theme::layout()),
        }
    }
}

impl Tab {
    pub fn leaves(&self) -> Vec<usize> {
        self.root.as_ref().map(Node::leaves).unwrap_or_default()
    }

    /// Rebuild the tree from the current preset, if there is one.
    pub fn reshape(&mut self) {
        if let Some(kind) = self.layout {
            self.root = preset(kind, &self.leaves());
        }
    }

    /// Drop panes whose window is gone. Focus moves to a pane next to the
    /// one that closed.
    pub fn retain(&mut self, live: &HashSet<usize>) -> bool {
        let order = self.leaves();
        let dead: Vec<usize> = order
            .iter()
            .copied()
            .filter(|id| !live.contains(id))
            .collect();
        if dead.is_empty() {
            return false;
        }
        for &id in &dead {
            if let Some(root) = self.root.take() {
                self.root = remove(root, id);
            }
        }
        if self.focus.is_some_and(|f| !live.contains(&f)) {
            let at = order
                .iter()
                .position(|&id| Some(id) == self.focus)
                .unwrap_or(0);
            let alive = |id: &&usize| live.contains(id);
            self.focus = order[..at]
                .iter()
                .rev()
                .find(alive)
                .or_else(|| order[at..].iter().find(alive))
                .copied();
            self.zoom = false;
        }
        self.reshape();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rects(n: &Node, r: Rect) -> Vec<(usize, Rect)> {
        let mut panes = Vec::new();
        n.layout(r, &mut panes, &mut Vec::new(), &mut Vec::new());
        panes
    }

    #[test]
    fn split_and_remove() {
        let mut n = Node::Leaf(1);
        assert!(n.split(1, 2, true));
        assert!(n.split(2, 3, false));
        assert_eq!(n.leaves(), vec![1, 2, 3]);
        let p = rects(&n, Rect::new(0, 0, 100, 40));
        assert_eq!(p[0].1, Rect::new(0, 0, 50, 40));
        assert_eq!(p[1].1, Rect::new(50, 0, 50, 20));
        assert_eq!(p[2].1, Rect::new(50, 20, 50, 20));
        let n = remove(n, 2).unwrap();
        assert_eq!(
            rects(&n, Rect::new(0, 0, 100, 40))[1].1,
            Rect::new(50, 0, 50, 40)
        );
        assert!(remove(Node::Leaf(1), 1).is_none());
    }

    #[test]
    fn presets_cover_the_area() {
        let area = Rect::new(0, 1, 120, 39);
        for (kind, name) in LAYOUTS.iter().enumerate() {
            for n in 1..8 {
                let ids: Vec<usize> = (0..n).collect();
                let tree = preset(kind, &ids).unwrap();
                assert_eq!(tree.leaves(), ids, "{name}");
                let cells: u32 = rects(&tree, area).iter().map(|(_, r)| r.area()).sum();
                assert_eq!(cells, area.area(), "{name} with {n}");
            }
        }
        // tall: the main pane on the left at 60%
        let p = rects(&preset(0, &[7, 8, 9]).unwrap(), Rect::new(0, 0, 100, 30));
        assert_eq!(p[0], (7, Rect::new(0, 0, 60, 30)));
    }

    #[test]
    fn neighbours_and_nudges() {
        let mut n = preset(0, &[1, 2, 3]).unwrap(); // 1 | (2 / 3)
        let p = rects(&n, Rect::new(0, 0, 100, 40));
        assert_eq!(neighbour(&p, 1, Dir::Right), Some(2));
        assert_eq!(neighbour(&p, 3, Dir::Up), Some(2));
        assert_eq!(neighbour(&p, 3, Dir::Left), Some(1));
        assert_eq!(neighbour(&p, 1, Dir::Left), None);
        assert!(n.nudge(3, true, 0.1)); // the side-by-side divider
        assert_eq!(rects(&n, Rect::new(0, 0, 100, 40))[0].1.width, 70);
        n.even();
        assert_eq!(rects(&n, Rect::new(0, 0, 90, 40))[0].1.width, 30);
        n.swap(1, 3);
        assert_eq!(n.leaves(), vec![3, 2, 1]);
    }

    #[test]
    fn closing_moves_focus_to_a_neighbour() {
        let mut tab = Tab {
            root: preset(3, &[1, 2, 3]),
            focus: Some(2),
            ..Tab::default()
        };
        tab.layout = Some(3);
        assert!(tab.retain(&HashSet::from([1, 3])));
        assert_eq!(tab.focus, Some(1));
        assert_eq!(tab.leaves(), vec![1, 3]);
    }
}
