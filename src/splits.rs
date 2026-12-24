//! Terminals that share a tab. Each has a pane next to the others', all in one row or one column, and a row in the list
//! at the tab's right. A window keeps a list of these splits; a terminal is in one of them at most, and one in none has
//! a tab of its own. Which way the panes run is a setting (`settings::TerminalSplit`), not a split's own.

use serde::{Deserialize, Serialize};

/// A terminal's pane, and how much of the split's length it has, compared with the others' shares.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pane {
    pub id: String,
    pub share: f32,
}

/// In state.json: `{"name": "Servers", "panes": [{"id": "t1", "share": 1.0}, …]}`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Split {
    /// The name given to the tab. Without one it goes by its first terminal's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub panes: Vec<Pane>,
    /// The terminal last typed in, which the tab goes back to.
    #[serde(skip)]
    pub last: String,
}

/// A divider leaves each of the two panes at least this much of their room.
const LEAST: f32 = 0.1;

impl Split {
    /// Its terminals, in the order of their panes.
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.panes.iter().map(|p| p.id.as_str())
    }

    fn at(&self, id: &str) -> Option<usize> {
        self.panes.iter().position(|p| p.id == id)
    }

    pub fn contains(&self, id: &str) -> bool {
        self.at(id).is_some()
    }

    /// The split with only the panes `keep` accepts, asked in order. None when that leaves fewer than two.
    pub fn only(&self, mut keep: impl FnMut(&str) -> bool) -> Option<Split> {
        let panes: Vec<Pane> = self.panes.iter().filter(|p| keep(&p.id)).cloned().collect();
        (panes.len() > 1).then(|| Split { panes, ..self.clone() })
    }

    /// The terminal to go to when `id` closes: the next one, or the one before the last.
    pub fn heir(&self, id: &str) -> Option<&str> {
        let i = self.at(id)?;
        self.panes.get(i + 1).or_else(|| self.panes.get(i.checked_sub(1)?)).map(|p| p.id.as_str())
    }

    /// The terminal `by` panes after `from`'s (before it, when negative), going round at the ends.
    pub fn step(&self, from: &str, by: isize) -> Option<&str> {
        let i = self.at(from)? as isize + by;
        self.panes.get(i.rem_euclid(self.panes.len() as isize) as usize).map(|p| p.id.as_str())
    }

    /// Move the divider between the panes of `a` and `b`: `a` gets `share` and `b` the rest of what the two have. A
    /// divider named by its panes is found also when others between them don't show, and not once either has closed.
    pub fn set_share(&mut self, a: &str, b: &str, share: f32) {
        let (Some(a), Some(b)) = (self.at(a), self.at(b)) else { return };
        let both = self.panes[a].share + self.panes[b].share;
        if share.is_finite() {
            self.panes[a].share = share.clamp(both * LEAST, both * (1. - LEAST));
            self.panes[b].share = both - self.panes[a].share;
        }
    }
}

/// Put `id` in the split of `at`, just after its pane or before it, leaving the split it was in. If `at` has a tab of its
/// own, that becomes a split of the two. The new pane gets as much room as the others have on average.
pub fn put_beside(splits: &mut Vec<Split>, at: &str, id: &str, after: bool) {
    if at == id {
        return;
    }
    splits.iter_mut().for_each(|s| s.panes.retain(|p| p.id != id));
    let i = splits.iter().position(|s| s.contains(at)).unwrap_or_else(|| {
        splits.push(Split { panes: vec![Pane { id: at.into(), share: 1. }], ..Default::default() });
        splits.len() - 1
    });
    let split = &mut splits[i];
    let average = split.panes.iter().map(|p| p.share).sum::<f32>() / split.panes.len() as f32;
    let place = split.at(at).map_or(split.panes.len(), |i| i + after as usize);
    split.panes.insert(place, Pane { id: id.into(), share: average });
    splits.retain(|s| s.panes.len() > 1);
}

/// Take a terminal out of its split. One left with a single terminal is no split.
pub fn close(splits: &mut Vec<Split>, id: &str) {
    *splits = splits.iter().filter_map(|s| s.only(|p| p != id)).collect();
}

/// Keep together only the terminals that share an owner (`owner` says whose each is, None for one that is gone):
/// a split whose terminals went different ways comes apart, and one whose terminals moved together stays.
pub fn part<O: PartialEq>(splits: &mut Vec<Split>, owner: impl Fn(&str) -> Option<O>) {
    let mut parted = vec![];
    for split in splits.iter() {
        let mut owners: Vec<O> = vec![];
        for o in split.ids().filter_map(&owner) {
            if !owners.contains(&o) {
                owners.push(o);
            }
        }
        parted.extend(owners.iter().filter_map(|o| split.only(|id| owner(id).as_ref() == Some(o))));
    }
    *splits = parted;
}

/// Repair splits read from a file: only terminals there are, each in one split, and shares that can be drawn.
pub fn repair(splits: &mut Vec<Split>, exists: impl Fn(&str) -> bool) {
    let mut seen = std::collections::HashSet::new();
    *splits = splits.iter().filter_map(|s| s.only(|id| exists(id) && seen.insert(id.to_string()))).collect();
    for split in splits {
        if split.panes.iter().any(|p| !p.share.is_finite() || p.share <= 0.) {
            split.panes.iter_mut().for_each(|p| p.share = 1.);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One tab with a, b and c.
    fn three() -> Vec<Split> {
        let mut splits = vec![];
        put_beside(&mut splits, "a", "b", true);
        put_beside(&mut splits, "b", "c", true);
        splits
    }

    fn ids(splits: &[Split]) -> Vec<Vec<&str>> {
        splits.iter().map(|s| s.ids().collect()).collect()
    }

    fn shares(split: &Split) -> Vec<f32> {
        split.panes.iter().map(|p| p.share).collect()
    }

    #[test]
    fn a_terminal_joins_a_tab_where_it_is_put() {
        let mut splits = three();
        assert_eq!((ids(&splits), shares(&splits[0])), (vec![vec!["a", "b", "c"]], vec![1., 1., 1.]));
        put_beside(&mut splits, "a", "d", true);
        put_beside(&mut splits, "a", "e", false);
        assert_eq!(ids(&splits), [["e", "a", "d", "b", "c"]]);
        // Moved within its tab, and beside itself.
        put_beside(&mut splits, "c", "e", true);
        put_beside(&mut splits, "c", "c", true);
        assert_eq!(ids(&splits), [["a", "d", "b", "c", "e"]]);
        // A new one gets the average, and the others keep how they compare.
        splits[0].set_share("a", "d", 1.5);
        put_beside(&mut splits, "a", "f", true);
        assert_eq!(shares(&splits[0]), [1.5, 1., 0.5, 1., 1., 1.]);
    }

    #[test]
    fn a_terminal_is_in_one_tab() {
        let mut splits = three();
        put_beside(&mut splits, "x", "c", true);
        assert_eq!(ids(&splits), [["a", "b"], ["x", "c"]]);
        // The other of a pair leaves no split of one.
        put_beside(&mut splits, "a", "x", true);
        assert_eq!(ids(&splits), [["a", "x", "b"]]);
        // A pair the other way round.
        let mut pair = vec![];
        put_beside(&mut pair, "a", "b", true);
        put_beside(&mut pair, "b", "a", true);
        assert_eq!(ids(&pair), [["b", "a"]]);
    }

    #[test]
    fn closing_one_goes_to_the_next() {
        let mut splits = three();
        let heir = |id| splits[0].heir(id);
        assert_eq!((heir("a"), heir("b"), heir("c"), heir("x")), (Some("b"), Some("c"), Some("b"), None));
        close(&mut splits, "b");
        assert_eq!(ids(&splits), [["a", "c"]]);
        close(&mut splits, "a");
        assert!(splits.is_empty(), "one terminal is no split");
    }

    #[test]
    fn stepping_goes_round() {
        let split = &three()[0];
        assert_eq!((split.step("a", 1), split.step("c", 1)), (Some("b"), Some("a")));
        assert_eq!((split.step("a", -1), split.step("x", 1)), (Some("c"), None));
    }

    #[test]
    fn terminals_moved_together_stay_split() {
        // All moved, as when their project becomes part of a workspace.
        let mut splits = three();
        put_beside(&mut splits, "c", "d", true);
        splits[0].name = Some("Servers".into());
        let before = splits.clone();
        part(&mut splits, |_| Some("there"));
        assert_eq!(splits, before);
        // Two of them went to another project: two splits, each with its own.
        part(&mut splits, |id| Some(if id == "a" || id == "d" { "here" } else { "there" }));
        assert_eq!(ids(&splits), [["a", "d"], ["b", "c"]]);
        // One left alone, and one that is gone.
        part(&mut splits, |id| (id != "d").then_some("here"));
        assert_eq!(ids(&splits), [["b", "c"]]);
    }

    #[test]
    fn a_divider_moves_between_its_two_panes() {
        let mut splits = three();
        splits[0].set_share("a", "b", 1.5);
        assert_eq!(shares(&splits[0]), [1.5, 0.5, 1.]);
        // Neither can be dragged away.
        splits[0].set_share("b", "c", 9.);
        assert!((splits[0].panes[2].share - 0.15).abs() < 1e-5);
        // With b not shown, a and c are on the sides of one divider.
        let mut splits = three();
        splits[0].set_share("a", "c", 0.5);
        assert_eq!(shares(&splits[0]), [0.5, 1., 1.5]);
        // One that closed while it was dragged, and a window with no size.
        splits[0].set_share("a", "x", 0.8);
        splits[0].set_share("a", "b", f32::NAN);
        assert_eq!(shares(&splits[0]), [0.5, 1., 1.5]);
    }

    #[test]
    fn saved_as_json_and_repaired() {
        let mut splits = vec![];
        put_beside(&mut splits, "a", "b", true);
        let json = serde_json::to_string(&splits).unwrap();
        assert_eq!(json, r#"[{"panes":[{"id":"a","share":1.0},{"id":"b","share":1.0}]}]"#);
        let mut back: Vec<Split> = serde_json::from_str(&json.replacen("1.0", "-3", 1)).unwrap();
        repair(&mut back, |_| true);
        assert_eq!(back, splits);
        // A terminal that is gone, and one in two splits.
        let mut broken = [three(), back].concat();
        repair(&mut broken, |id| id != "c");
        assert_eq!(ids(&broken), [["a", "b"]]);
        repair(&mut broken, |id| id == "a");
        assert!(broken.is_empty());
    }
}
