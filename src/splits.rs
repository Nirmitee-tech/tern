//! Terminals split into panes: a tree whose leaves each show one terminal (by id) and whose inner nodes put two parts
//! side by side or one above the other. Splitting a pane again nests, so any mix of rows and columns can be made, a
//! 2×2 grid among them. A window keeps a list of these trees; a terminal has a pane in one of them at most, and one
//! in none shows alone.

use serde::{Deserialize, Serialize};

/// How a split places its second part: to the right of the first, or below it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Axis {
    Right,
    Down,
}

/// Which way to move from a pane to the one next to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

impl Dir {
    pub fn from_key(key: &str) -> Option<Dir> {
        match key {
            "left" => Some(Dir::Left),
            "right" => Some(Dir::Right),
            "up" => Some(Dir::Up),
            "down" => Some(Dir::Down),
            _ => None,
        }
    }
}

/// In state.json: `{"pane": "t1"}`, or `{"split": {"axis": "right", "ratio": 0.5, "first": …, "second": …}}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Node {
    Pane(String),
    Split(Box<Split>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Split {
    pub axis: Axis,
    /// The first part's share of the split's width (Right) or height (Down).
    pub ratio: f32,
    pub first: Node,
    pub second: Node,
}

/// A part's place in the whole, as shares of its width and height (0–1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const WHOLE: Rect = Rect { x: 0., y: 0., w: 1., h: 1. };

    /// The places of a split's two parts in it.
    pub fn parts(self, axis: Axis, ratio: f32) -> (Rect, Rect) {
        match axis {
            Axis::Right => {
                let w = self.w * ratio;
                (Rect { w, ..self }, Rect { x: self.x + w, w: self.w - w, ..self })
            }
            Axis::Down => {
                let h = self.h * ratio;
                (Rect { h, ..self }, Rect { y: self.y + h, h: self.h - h, ..self })
            }
        }
    }
}

/// How far a divider can be dragged: each part keeps at least this share of the split.
const MIN_RATIO: f32 = 0.1;

fn clamp_ratio(r: f32) -> f32 {
    if r.is_finite() { r.clamp(MIN_RATIO, 1. - MIN_RATIO) } else { 0.5 }
}

impl Node {
    /// The terminals that have a pane, in reading order (left to right, top to bottom within each split).
    pub fn leaves(&self) -> Vec<&str> {
        match self {
            Node::Pane(id) => vec![id.as_str()],
            Node::Split(s) => {
                let mut v = s.first.leaves();
                v.extend(s.second.leaves());
                v
            }
        }
    }

    pub fn contains(&self, id: &str) -> bool {
        match self {
            Node::Pane(p) => p == id,
            Node::Split(s) => s.first.contains(id) || s.second.contains(id),
        }
    }

    pub fn is_split(&self) -> bool {
        matches!(self, Node::Split(_))
    }

    /// The tree with only the panes `keep` accepts, asked in reading order: where one part of a split has none left,
    /// the other takes its place. None when no pane is left.
    pub fn only(&self, keep: &mut dyn FnMut(&str) -> bool) -> Option<Node> {
        match self {
            Node::Pane(id) => keep(id).then(|| self.clone()),
            Node::Split(s) => match (s.first.only(keep), s.second.only(keep)) {
                (Some(first), Some(second)) => Some(Node::Split(Box::new(Split { axis: s.axis, ratio: s.ratio, first, second }))),
                (first, second) => first.or(second),
            },
        }
    }

    /// The pane to move to when `id`'s closes: the nearest of those that take its space.
    pub fn heir(&self, id: &str) -> Option<&str> {
        let Node::Split(s) = self else { return None };
        match (&s.first, &s.second) {
            (Node::Pane(p), rest) if p == id => rest.leaves().first().copied(),
            (rest, Node::Pane(p)) if p == id => rest.leaves().last().copied(),
            (first, second) => first.heir(id).or_else(|| second.heir(id)),
        }
    }

    /// Split `at`'s pane: `new` goes to its right or below it, each with half the space.
    fn split(&mut self, at: &str, axis: Axis, new: &str) {
        match self {
            Node::Pane(id) if id == at => {
                let (first, second) = (Node::Pane(id.clone()), Node::Pane(new.to_string()));
                *self = Node::Split(Box::new(Split { axis, ratio: 0.5, first, second }));
            }
            Node::Pane(_) => {}
            Node::Split(s) => {
                s.first.split(at, axis, new);
                s.second.split(at, axis, new);
            }
        }
    }

    /// Set the ratio of the split whose divider is between the panes of `a` (in its first part) and `b` (in its
    /// second). Naming a divider by two panes finds it in the whole tree too when only some of the panes are shown,
    /// and finds nothing once either has closed.
    pub fn set_ratio(&mut self, a: &str, b: &str, ratio: f32) {
        let Node::Split(s) = self else { return };
        match (s.first.contains(a), s.second.contains(b)) {
            (true, true) => s.ratio = clamp_ratio(ratio),
            (true, false) => s.first.set_ratio(a, b, ratio),
            (false, _) => s.second.set_ratio(a, b, ratio),
        }
    }

    fn repair_ratios(&mut self) {
        if let Node::Split(s) = self {
            s.ratio = clamp_ratio(s.ratio);
            s.first.repair_ratios();
            s.second.repair_ratios();
        }
    }

    /// Each pane's terminal and place in the whole.
    fn rects(&self, area: Rect) -> Vec<(&str, Rect)> {
        match self {
            Node::Pane(id) => vec![(id.as_str(), area)],
            Node::Split(s) => {
                let (a, b) = area.parts(s.axis, s.ratio);
                let mut v = s.first.rects(a);
                v.extend(s.second.rects(b));
                v
            }
        }
    }

    /// The pane next to `from`'s in `dir`: of those that touch its edge on that side, the one that shares most of that
    /// edge; between equals, the first in reading order.
    pub fn neighbour(&self, from: &str, dir: Dir) -> Option<&str> {
        const EPS: f32 = 1e-4;
        let rects = self.rects(Rect::WHOLE);
        let (_, a) = *rects.iter().find(|(id, _)| *id == from)?;
        let overlap = |lo1: f32, len1: f32, lo2: f32, len2: f32| (lo1 + len1).min(lo2 + len2) - lo1.max(lo2);
        let mut best: Option<(&str, f32)> = None;
        for (id, b) in rects {
            let (gap, shared) = match dir {
                Dir::Right => (b.x - (a.x + a.w), overlap(a.y, a.h, b.y, b.h)),
                Dir::Left => (a.x - (b.x + b.w), overlap(a.y, a.h, b.y, b.h)),
                Dir::Down => (b.y - (a.y + a.h), overlap(a.x, a.w, b.x, b.w)),
                Dir::Up => (a.y - (b.y + b.h), overlap(a.x, a.w, b.x, b.w)),
            };
            if gap.abs() < EPS && shared > EPS && best.is_none_or(|(_, most)| shared > most + EPS) {
                best = Some((id, shared));
            }
        }
        best.map(|(id, _)| id)
    }
}

/// Put `new` in a pane to the right of `at`'s or below it. A terminal has one pane, so `new` leaves the one it had; if
/// `at` shows alone, this starts a split of its own.
pub fn put_beside(splits: &mut Vec<Node>, at: &str, axis: Axis, new: &str) {
    if at == new {
        return;
    }
    let mut rest: Vec<Node> = splits.iter().filter_map(|t| t.only(&mut |id| id != new)).collect();
    match rest.iter_mut().find(|t| t.contains(at)) {
        Some(tree) => tree.split(at, axis, new),
        None => {
            let mut tree = Node::Pane(at.to_string());
            tree.split(at, axis, new);
            rest.push(tree);
        }
    }
    rest.retain(Node::is_split);
    *splits = rest;
}

/// Close a terminal's pane. A split left with one pane is no split.
pub fn close(splits: &mut Vec<Node>, id: &str) {
    *splits = splits.iter().filter_map(|t| t.only(&mut |p| p != id)).filter(Node::is_split).collect();
}

/// Keep together only the terminals that share an owner (`owner` says whose each is, None for one that is gone):
/// a split whose terminals went different ways comes apart, and one whose terminals moved together stays.
pub fn part<O: PartialEq>(splits: &mut Vec<Node>, owner: impl Fn(&str) -> Option<O>) {
    let mut parted = vec![];
    for tree in splits.iter() {
        let mut owners: Vec<O> = vec![];
        for o in tree.leaves().into_iter().filter_map(&owner) {
            if !owners.contains(&o) {
                owners.push(o);
            }
        }
        parted.extend(owners.iter().filter_map(|o| tree.only(&mut |id| owner(id).as_ref() == Some(o))).filter(Node::is_split));
    }
    *splits = parted;
}

/// Repair splits read from a file: only terminals there are, each in one pane, and dividers where a drag can put them.
pub fn repair(splits: &mut Vec<Node>, exists: impl Fn(&str) -> bool) {
    let mut seen = std::collections::HashSet::new();
    *splits = splits.iter().filter_map(|t| t.only(&mut |id| exists(id) && seen.insert(id.to_string()))).filter(Node::is_split).collect();
    splits.iter_mut().for_each(Node::repair_ratios);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pane(id: &str) -> Node {
        Node::Pane(id.into())
    }

    /// a | b, then each split down: a 2×2 grid of a b over c d.
    fn grid() -> Vec<Node> {
        let mut splits = vec![];
        put_beside(&mut splits, "a", Axis::Right, "b");
        put_beside(&mut splits, "a", Axis::Down, "c");
        put_beside(&mut splits, "b", Axis::Down, "d");
        splits
    }

    fn leaves(splits: &[Node]) -> Vec<Vec<&str>> {
        splits.iter().map(Node::leaves).collect()
    }

    #[test]
    fn splitting_nests_into_any_layout() {
        let splits = grid();
        assert_eq!(leaves(&splits), [["a", "c", "b", "d"]]);
        let r: Vec<_> = splits[0].rects(Rect::WHOLE).into_iter().map(|(id, r)| (id, r.x, r.y, r.w, r.h)).collect();
        assert_eq!(r, [("a", 0., 0., 0.5, 0.5), ("c", 0., 0.5, 0.5, 0.5), ("b", 0.5, 0., 0.5, 0.5), ("d", 0.5, 0.5, 0.5, 0.5)]);
        let mut same = grid();
        put_beside(&mut same, "a", Axis::Right, "a");
        assert_eq!(same, splits, "a terminal can't sit beside itself");
    }

    #[test]
    fn a_terminal_has_one_pane() {
        // From the bottom right to beside a, in the same split.
        let mut splits = grid();
        put_beside(&mut splits, "a", Axis::Right, "d");
        assert_eq!(leaves(&splits), [["a", "d", "c", "b"]]);
        // Beside a terminal shown alone, which starts a second split; taking one of a pair's leaves no split of it.
        put_beside(&mut splits, "e", Axis::Down, "d");
        assert_eq!(leaves(&splits), [vec!["a", "c", "b"], vec!["e", "d"]]);
        put_beside(&mut splits, "b", Axis::Down, "d");
        assert_eq!(leaves(&splits), [["a", "c", "b", "d"]]);
        // The other of a pair, put on its other side.
        let mut pair = vec![];
        put_beside(&mut pair, "a", Axis::Right, "b");
        put_beside(&mut pair, "b", Axis::Down, "a");
        assert_eq!(leaves(&pair), [["b", "a"]]);
    }

    #[test]
    fn closing_a_pane_gives_its_space_to_its_neighbour() {
        let mut splits = grid();
        assert_eq!(splits[0].heir("c"), Some("a"));
        close(&mut splits, "c");
        assert_eq!(splits[0].rects(Rect::WHOLE)[0], ("a", Rect { x: 0., y: 0., w: 0.5, h: 1. }));
        // a's space goes to the two stacked beside it, of which the top one is next.
        assert_eq!(splits[0].heir("a"), Some("b"));
        close(&mut splits, "a");
        assert_eq!(leaves(&splits), [["b", "d"]]);
        assert_eq!(splits[0].heir("x"), None);
        close(&mut splits, "d");
        assert!(splits.is_empty(), "one pane is no split");
    }

    #[test]
    fn terminals_moved_together_stay_split() {
        // All four moved, as when their project becomes part of a workspace.
        let mut splits = grid();
        part(&mut splits, |_| Some("there"));
        assert_eq!(splits, grid());
        // Two of them went to another project: two splits, each with its own.
        part(&mut splits, |id| Some(if id == "a" || id == "d" { "here" } else { "there" }));
        assert_eq!(leaves(&splits), [["a", "d"], ["c", "b"]]);
        // One left alone, and one that is gone.
        part(&mut splits, |id| (id != "d").then_some("here"));
        assert_eq!(leaves(&splits), [["c", "b"]]);
    }

    #[test]
    fn moving_to_the_pane_next_door() {
        let splits = grid();
        let next = |from: &str, dir| splits[0].neighbour(from, dir);
        assert_eq!((next("a", Dir::Right), next("a", Dir::Down)), (Some("b"), Some("c")));
        assert_eq!((next("d", Dir::Up), next("d", Dir::Left)), (Some("b"), Some("c")));
        assert_eq!((next("a", Dir::Left), next("a", Dir::Up)), (None, None));
        // One on the left beside two stacked: from either of those left is the tall one, and from it right is the top
        // one, or the taller once their divider has moved.
        let mut splits = vec![];
        put_beside(&mut splits, "a", Axis::Right, "b");
        put_beside(&mut splits, "b", Axis::Down, "c");
        assert_eq!(splits[0].neighbour("c", Dir::Left), Some("a"));
        assert_eq!(splits[0].neighbour("a", Dir::Right), Some("b"));
        splits[0].set_ratio("b", "c", 0.3);
        assert_eq!(splits[0].neighbour("a", Dir::Right), Some("c"));
    }

    #[test]
    fn a_divider_is_named_by_the_panes_on_its_sides() {
        let mut splits = grid();
        let ratio = |t: &Node| match t {
            Node::Split(s) => s.ratio,
            Node::Pane(_) => 0.,
        };
        let parts = |t: &Node| match t {
            Node::Split(s) => (ratio(&s.first), ratio(&s.second)),
            Node::Pane(_) => (0., 0.),
        };
        splits[0].set_ratio("c", "d", 0.7);
        assert_eq!((ratio(&splits[0]), parts(&splits[0])), (0.7, (0.5, 0.5)));
        splits[0].set_ratio("b", "d", 2.);
        assert_eq!((ratio(&splits[0]), parts(&splits[0])), (0.7, (0.5, 1. - MIN_RATIO)));
        // With c not shown, a and d are on the sides of the same divider as before.
        let shown = splits[0].only(&mut |id| id != "c").unwrap();
        assert_eq!((shown.leaves(), ratio(&shown)), (vec!["a", "b", "d"], 0.7));
        splits[0].set_ratio("a", "d", 0.4);
        assert_eq!(ratio(&splits[0]), 0.4);
        // One that closed while it was dragged.
        splits[0].set_ratio("a", "x", 0.8);
        assert_eq!((ratio(&splits[0]), parts(&splits[0])), (0.4, (0.5, 1. - MIN_RATIO)));
        assert_eq!(clamp_ratio(f32::NAN), 0.5);
    }

    #[test]
    fn saved_as_json_and_repaired() {
        let mut splits = vec![];
        put_beside(&mut splits, "a", Axis::Down, "b");
        let json = serde_json::to_string(&splits).unwrap();
        assert_eq!(json, r#"[{"split":{"axis":"down","ratio":0.5,"first":{"pane":"a"},"second":{"pane":"b"}}}]"#);
        let mut back: Vec<Node> = serde_json::from_str(&json.replace("0.5", "7")).unwrap();
        repair(&mut back, |_| true);
        splits[0].set_ratio("a", "b", 1.);
        assert_eq!(back, splits);
        // A terminal that is gone, and one in two splits.
        let mut broken = [grid(), back].concat();
        repair(&mut broken, |id| id != "d");
        assert_eq!(leaves(&broken), [["a", "c", "b"]]);
        repair(&mut broken, |id| id == "a");
        assert_eq!((broken.is_empty(), pane("a").is_split()), (true, false));
    }
}
