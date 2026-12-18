//! A project's terminals split into panes: a tree whose leaves each show one terminal (by id) and
//! whose inner nodes put two parts side by side or one above the other. Splitting a part again
//! nests, so any mix of rows and columns can be made, a 2×2 grid among them.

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

/// In settings: `{"pane": "t1"}`, or `{"split": {"axis": "right", "ratio": 0.5, "first": …, "second": …}}`.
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

    fn parts(self, axis: Axis, ratio: f32) -> (Rect, Rect) {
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
pub const MIN_RATIO: f32 = 0.1;

pub fn clamp_ratio(r: f32) -> f32 {
    if r.is_finite() { r.clamp(MIN_RATIO, 1. - MIN_RATIO) } else { 0.5 }
}

/// Which part of a split to go into, from the root: false for the first, true for the second.
pub type Path = Vec<bool>;

impl Node {
    /// The terminals shown, in reading order (left to right, top to bottom within each split).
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
        self.leaves().contains(&id)
    }

    pub fn is_split(&self) -> bool {
        matches!(self, Node::Split(_))
    }

    /// Split the pane showing `at`: `new` goes to its right or below it, each with half the space.
    /// A terminal shows in one pane only, so `new` leaves the pane it was in first. False when no
    /// pane shows `at`, or `new` is `at`.
    pub fn split(&mut self, at: &str, axis: Axis, new: &str) -> bool {
        if at == new || !self.contains(at) {
            return false;
        }
        if self.contains(new) {
            let Some(rest) = self.clone().without(new).0 else { return false };
            *self = rest;
        }
        self.split_leaf(at, axis, new)
    }

    fn split_leaf(&mut self, at: &str, axis: Axis, new: &str) -> bool {
        match self {
            Node::Pane(id) if id == at => {
                let first = Node::Pane(id.clone());
                *self = Node::Split(Box::new(Split { axis, ratio: 0.5, first, second: Node::Pane(new.to_string()) }));
                true
            }
            Node::Pane(_) => false,
            Node::Split(s) => s.first.split_leaf(at, axis, new) || s.second.split_leaf(at, axis, new),
        }
    }

    /// Show `new` in the pane that shows `old`. False when no pane shows `old`, or `new` already
    /// has a pane.
    pub fn replace(&mut self, old: &str, new: &str) -> bool {
        if self.contains(new) {
            return false;
        }
        self.replace_leaf(old, new)
    }

    fn replace_leaf(&mut self, old: &str, new: &str) -> bool {
        match self {
            Node::Pane(id) if id == old => {
                *id = new.to_string();
                true
            }
            Node::Pane(_) => false,
            Node::Split(s) => s.first.replace_leaf(old, new) || s.second.replace_leaf(old, new),
        }
    }

    /// The tree without the pane showing `id`: the other part of its split takes the split's
    /// place. Also the terminal that took its space (the nearest in that other part), to move to.
    /// None for the tree when `id` was its only pane.
    pub fn without(self, id: &str) -> (Option<Node>, Option<String>) {
        match self {
            Node::Pane(p) if p == id => (None, None),
            Node::Pane(_) => (Some(self), None),
            Node::Split(s) => {
                let Split { axis, ratio, first, second } = *s;
                if first.contains(id) {
                    match first.without(id) {
                        (None, _) => {
                            let next = second.leaves().first().map(|s| s.to_string());
                            (Some(second), next)
                        }
                        (Some(first), next) => (Some(Node::Split(Box::new(Split { axis, ratio, first, second }))), next),
                    }
                } else if second.contains(id) {
                    match second.without(id) {
                        (None, _) => {
                            let next = first.leaves().last().map(|s| s.to_string());
                            (Some(first), next)
                        }
                        (Some(second), next) => (Some(Node::Split(Box::new(Split { axis, ratio, first, second }))), next),
                    }
                } else {
                    (Some(Node::Split(Box::new(Split { axis, ratio, first, second }))), None)
                }
            }
        }
    }

    /// The tree with only the panes whose terminal `keep` accepts, and each terminal shown once.
    /// None when none is left.
    pub fn retain(self, keep: &dyn Fn(&str) -> bool) -> Option<Node> {
        let mut seen = std::collections::HashSet::new();
        let drop: Vec<String> = self.leaves().into_iter().filter(|id| !keep(id) || !seen.insert(id.to_string())).map(String::from).collect();
        let mut tree = Some(self);
        for id in drop {
            tree = tree.and_then(|t| t.without_one(&id));
        }
        tree
    }

    /// Like `without`, but takes out only the last pane showing `id` (a tree read from a file may
    /// show one twice).
    fn without_one(self, id: &str) -> Option<Node> {
        match self {
            Node::Pane(p) if p == id => None,
            Node::Pane(_) => Some(self),
            Node::Split(s) => {
                let Split { axis, ratio, first, second } = *s;
                if second.contains(id) {
                    match second.without_one(id) {
                        None => Some(first),
                        Some(second) => Some(Node::Split(Box::new(Split { axis, ratio, first, second }))),
                    }
                } else {
                    match first.without_one(id) {
                        None => Some(second),
                        Some(first) => Some(Node::Split(Box::new(Split { axis, ratio, first, second }))),
                    }
                }
            }
        }
    }

    /// Each pane's terminal and place in the whole.
    pub fn rects(&self, area: Rect) -> Vec<(&str, Rect)> {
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

    /// The split at `path` and its place in the whole.
    pub fn split_at(&self, path: &[bool], area: Rect) -> Option<(&Split, Rect)> {
        let Node::Split(s) = self else { return None };
        match path.split_first() {
            None => Some((s, area)),
            Some((&second, rest)) => {
                let (a, b) = area.parts(s.axis, s.ratio);
                if second { s.second.split_at(rest, b) } else { s.first.split_at(rest, a) }
            }
        }
    }

    pub fn set_ratio(&mut self, path: &[bool], ratio: f32) {
        let Node::Split(s) = self else { return };
        match path.split_first() {
            None => s.ratio = clamp_ratio(ratio),
            Some((&second, rest)) => (if second { &mut s.second } else { &mut s.first }).set_ratio(rest, ratio),
        }
    }

    /// Ratios read from a file kept within what a drag allows.
    pub fn repaired(mut self) -> Node {
        if let Node::Split(s) = &mut self {
            s.ratio = clamp_ratio(s.ratio);
            s.first = s.first.clone().repaired();
            s.second = s.second.clone().repaired();
        }
        self
    }

    /// The pane next to `from`'s in `dir`: of those whose edge touches its edge on that side and
    /// that overlap it along that edge, the one that overlaps it most, else the nearest.
    pub fn neighbour(&self, from: &str, dir: Dir) -> Option<String> {
        const EPS: f32 = 1e-4;
        let rects = self.rects(Rect::WHOLE);
        let (_, a) = *rects.iter().find(|(id, _)| *id == from)?;
        let overlap = |lo1: f32, hi1: f32, lo2: f32, hi2: f32| (hi1.min(hi2) - lo1.max(lo2)).max(0.);
        rects
            .iter()
            .filter(|(id, _)| *id != from)
            .filter_map(|(id, b)| {
                let (touches, along) = match dir {
                    Dir::Right => ((b.x - (a.x + a.w)).abs() < EPS, overlap(a.y, a.y + a.h, b.y, b.y + b.h)),
                    Dir::Left => (((b.x + b.w) - a.x).abs() < EPS, overlap(a.y, a.y + a.h, b.y, b.y + b.h)),
                    Dir::Down => ((b.y - (a.y + a.h)).abs() < EPS, overlap(a.x, a.x + a.w, b.x, b.x + b.w)),
                    Dir::Up => (((b.y + b.h) - a.y).abs() < EPS, overlap(a.x, a.x + a.w, b.x, b.x + b.w)),
                };
                (touches && along > EPS).then_some((*id, along, b))
            })
            // Most overlap; between equals the one nearest the top left, as reading goes.
            .max_by(|(_, o1, b1), (_, o2, b2)| o1.total_cmp(o2).then((b2.y, b2.x).partial_cmp(&(b1.y, b1.x)).unwrap_or(std::cmp::Ordering::Equal)))
            .map(|(id, ..)| id.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pane(id: &str) -> Node {
        Node::Pane(id.into())
    }

    /// a | b, then each split down: a 2×2 grid of a c / b d.
    fn grid() -> Node {
        let mut t = pane("a");
        assert!(t.split("a", Axis::Right, "b"));
        assert!(t.split("a", Axis::Down, "c"));
        assert!(t.split("b", Axis::Down, "d"));
        t
    }

    #[test]
    fn splitting_nests_into_any_layout() {
        let t = grid();
        assert_eq!(t.leaves(), ["a", "c", "b", "d"]);
        let r: Vec<_> = t.rects(Rect::WHOLE).into_iter().map(|(id, r)| (id, r.x, r.y, r.w, r.h)).collect();
        assert_eq!(r, [("a", 0., 0., 0.5, 0.5), ("c", 0., 0.5, 0.5, 0.5), ("b", 0.5, 0., 0.5, 0.5), ("d", 0.5, 0.5, 0.5, 0.5)]);
        let mut t = pane("a");
        assert!(!t.split("x", Axis::Right, "b"), "no pane shows x");
        assert!(!t.split("a", Axis::Right, "a"), "a terminal can't sit beside itself");
        assert_eq!(t, pane("a"));
    }

    #[test]
    fn a_terminal_shows_in_one_pane_only() {
        let mut t = grid();
        // d moves from the bottom right to beside a.
        assert!(t.split("a", Axis::Right, "d"));
        assert_eq!(t.leaves(), ["a", "d", "c", "b"]);
        assert!(!t.replace("a", "b"), "b already has a pane");
        assert!(t.replace("a", "e"));
        assert_eq!(t.leaves(), ["e", "d", "c", "b"]);
    }

    #[test]
    fn closing_a_pane_gives_its_space_to_its_neighbour() {
        let (t, next) = grid().without("c");
        let t = t.unwrap();
        assert_eq!(next.as_deref(), Some("a"));
        assert_eq!(t.rects(Rect::WHOLE)[0], ("a", Rect { x: 0., y: 0., w: 0.5, h: 1. }));
        let (t, next) = t.without("a");
        assert_eq!(next.as_deref(), Some("b"));
        let (t, next) = t.unwrap().without("b");
        assert_eq!((t, next.as_deref()), (Some(pane("d")), Some("d")));
        assert_eq!(pane("d").without("d"), (None, None));
        assert_eq!(pane("d").without("x"), (Some(pane("d")), None));
    }

    #[test]
    fn closed_terminals_and_repeats_are_dropped() {
        let t = grid().retain(&|id| id != "b" && id != "d").unwrap();
        assert_eq!(t.leaves(), ["a", "c"]);
        assert_eq!(grid().retain(&|_| false), None);
        let twice = Node::Split(Box::new(Split { axis: Axis::Right, ratio: 0.5, first: pane("a"), second: pane("a") }));
        assert_eq!(twice.retain(&|_| true), Some(pane("a")));
    }

    #[test]
    fn moving_to_the_pane_next_door() {
        let t = grid();
        assert_eq!(t.neighbour("a", Dir::Right).as_deref(), Some("b"));
        assert_eq!(t.neighbour("a", Dir::Down).as_deref(), Some("c"));
        assert_eq!(t.neighbour("d", Dir::Up).as_deref(), Some("b"));
        assert_eq!(t.neighbour("d", Dir::Left).as_deref(), Some("c"));
        assert_eq!(t.neighbour("a", Dir::Left), None);
        assert_eq!(t.neighbour("a", Dir::Up), None);
        // One pane on the left beside two stacked: from either of the stacked, left is the tall one;
        // from the tall one, right is the top one.
        let mut t = pane("a");
        t.split("a", Axis::Right, "b");
        t.split("b", Axis::Down, "c");
        assert_eq!(t.neighbour("c", Dir::Left).as_deref(), Some("a"));
        assert_eq!(t.neighbour("a", Dir::Right).as_deref(), Some("b"));
    }

    #[test]
    fn dividers_move_within_limits() {
        let mut t = grid();
        t.set_ratio(&[], 0.7);
        t.set_ratio(&[true], 2.);
        let (root, area) = t.split_at(&[], Rect::WHOLE).unwrap();
        assert_eq!((root.ratio, area), (0.7, Rect::WHOLE));
        let (right, area) = t.split_at(&[true], Rect::WHOLE).unwrap();
        assert_eq!(right.ratio, 1. - MIN_RATIO);
        assert!((area.x - 0.7).abs() < 1e-6 && (area.w - 0.3).abs() < 1e-6);
        assert!(t.split_at(&[true, false], Rect::WHOLE).is_none(), "a pane is no split");
        assert_eq!(clamp_ratio(f32::NAN), 0.5);
    }

    #[test]
    fn saved_as_json() {
        let mut t = pane("a");
        t.split("a", Axis::Down, "b");
        let json = serde_json::to_string(&t).unwrap();
        assert_eq!(json, r#"{"split":{"axis":"down","ratio":0.5,"first":{"pane":"a"},"second":{"pane":"b"}}}"#);
        let back: Node = serde_json::from_str(&json.replace("0.5", "7")).unwrap();
        assert_eq!(back.repaired().split_at(&[], Rect::WHOLE).unwrap().0.ratio, 1. - MIN_RATIO);
    }
}
