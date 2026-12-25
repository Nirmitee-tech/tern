//! What the chat shows, one under the other, and how what is added to a conversation changes it.

use std::path::{Path, PathBuf};

use super::transcript::{Edit, Item, Kind, Step};
use crate::markdown::Block;

/// The most kept. What is older goes from the top, as it does from a terminal.
const MOST: usize = 600;

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    /// `open`: all of a long one is shown.
    Prompt {
        id: String,
        parent: Option<String>,
        text: String,
        pictures: usize,
        open: bool,
    },
    Reply {
        text: String,
        blocks: Option<Vec<Block>>,
    },
    /// What the agent did between two things it said.
    Steps {
        steps: Vec<Done>,
        open: bool,
    },
    /// The files changed since the prompt before, after the last that was said and done.
    Files {
        files: Vec<Changed>,
        open: bool,
    },
    Note(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Done {
    pub step: Step,
    pub went: Went,
    /// A command that failed may have changed files before it did.
    pub edits: Vec<Edit>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Went {
    /// Not over yet, or it was stopped.
    On,
    Well,
    Wrong,
}

/// A file the agent changed, with all its edits together.
#[derive(Clone, Debug, PartialEq)]
pub struct Changed {
    pub path: PathBuf,
    /// Where its last edit was that says so.
    pub line: Option<u32>,
    /// None when it isn't known of every edit.
    pub lines: Option<(usize, usize)>,
    pub kind: Kind,
}

/// Add to the rows. Returns the first that is new or different, and how many went from the top.
pub fn add(rows: &mut Vec<Row>, items: Vec<Item>) -> (usize, usize) {
    if items.is_empty() {
        return (rows.len(), 0);
    }
    // The files changed move down, below what is added.
    let mut from = rows.len() - matches!(rows.last(), Some(Row::Files { .. })) as usize;
    for item in items {
        match item {
            Item::Prompt { id, parent, text, pictures } => {
                // Another prompt in the same place: Claude was taken back to there, and what came after is gone.
                let same = |row: &Row| matches!(row, Row::Prompt { parent: p, .. } if p.is_some() && *p == parent);
                if let Some(ix) = rows.iter().rposition(same) {
                    rows.truncate(ix);
                    from = from.min(ix);
                }
                rows.push(Row::Prompt { id, parent, text, pictures, open: false });
            }
            Item::Reply { text, blocks } => rows.push(Row::Reply { text, blocks }),
            Item::Note(text) => rows.push(Row::Note(text)),
            Item::Back(turns) => {
                // A command to the shell isn't one of them.
                let turn = |row: &Row| matches!(row, Row::Prompt { text, .. } if !text.starts_with("! "));
                let mut prompts = rows.iter().enumerate().rev().filter(|(_, row)| turn(row)).map(|(ix, _)| ix);
                if let Some(ix) = turns.checked_sub(1).and_then(|n| prompts.nth(n)) {
                    rows.truncate(ix);
                    from = from.min(ix);
                }
            }
            Item::Started(_) | Item::Over(_) | Item::Model(_) => {}
            Item::Step(step) => {
                let done = Done { step, went: Went::On, edits: vec![] };
                match rows.iter_mut().enumerate().rfind(|(_, row)| !matches!(row, Row::Files { .. })) {
                    Some((ix, Row::Steps { steps, .. })) => {
                        steps.push(done);
                        from = from.min(ix);
                    }
                    _ => rows.push(Row::Steps { steps: vec![done], open: false }),
                }
            }
            Item::Outcome { id, failed, edits } => {
                let steps = rows.iter_mut().enumerate().rev().filter_map(|(ix, row)| if let Row::Steps { steps, .. } = row { Some((ix, steps)) } else { None });
                let found = steps.into_iter().find_map(|(ix, steps)| Some((ix, steps.iter_mut().find(|done| done.step.id == id)?)));
                if let Some((ix, done)) = found {
                    done.went = if failed { Went::Wrong } else { Went::Well };
                    // Codex told of them before, in a line of their own.
                    if !edits.is_empty() {
                        done.edits = edits;
                    }
                    from = from.min(ix);
                }
            }
        }
    }
    list_files(rows, from);
    let gone = rows.len().saturating_sub(MOST);
    rows.drain(..gone);
    (from.saturating_sub(gone), gone)
}

/// Put the files changed at the end of each turn, from the one that has the row before `from`.
fn list_files(rows: &mut Vec<Row>, from: usize) {
    let mut turn = rows[..from.min(rows.len())].iter().rposition(|row| matches!(row, Row::Prompt { .. })).unwrap_or(0);
    let mut open = false;
    let close = |rows: &mut Vec<Row>, turn: usize, open: bool| {
        let files = changed(&rows[turn..]);
        if !files.is_empty() {
            rows.push(Row::Files { files, open });
        }
    };
    for row in rows.split_off(turn) {
        match row {
            Row::Files { open: was, .. } => open = was,
            Row::Prompt { .. } => {
                close(rows, turn, std::mem::take(&mut open));
                turn = rows.len();
                rows.push(row);
            }
            _ => rows.push(row),
        }
    }
    close(rows, turn, open);
}

/// The files the agent changed, in the order it first did.
pub fn changed(rows: &[Row]) -> Vec<Changed> {
    let mut files: Vec<Changed> = vec![];
    let steps = rows.iter().filter_map(|row| if let Row::Steps { steps, .. } = row { Some(steps) } else { None }).flatten();
    for edit in steps.flat_map(|done| &done.edits) {
        match files.iter_mut().find(|file| file.path == edit.path) {
            Some(file) => {
                file.line = edit.line.or(file.line);
                file.lines = file.lines.zip(edit.lines).map(|((a, r), (added, removed))| (a + added, r + removed));
                file.kind = match (file.kind, edit.kind) {
                    (Kind::Created, Kind::Changed) => Kind::Created,
                    (Kind::Deleted, Kind::Created) => Kind::Changed,
                    (_, kind) => kind,
                };
            }
            None => files.push(Changed { path: edit.path.clone(), line: edit.line, lines: edit.lines, kind: edit.kind }),
        }
    }
    files
}

/// The lines added and removed in all of them, when that is known of each.
pub fn total(files: &[Changed]) -> Option<(usize, usize)> {
    files.iter().try_fold((0, 0), |(a, r), file| file.lines.map(|(added, removed)| (a + added, r + removed)))
}

/// Whether the files of the whole conversation are more than what its end shows already.
pub fn more_than_last(rows: &[Row]) -> bool {
    let lists = rows.iter().filter(|row| matches!(row, Row::Files { .. })).count();
    lists > 1 || !matches!(rows.last(), Some(Row::Files { .. }))
}

/// Which of its steps a row shows while it is closed: the last. What the others changed is listed at the turn's end.
pub fn shown(steps: &[Done], open: bool) -> impl Iterator<Item = (usize, &Done)> {
    let last = steps.len().saturating_sub(1);
    let few = steps.len() <= 3;
    steps.iter().enumerate().filter(move |(ix, _)| open || few || *ix == last)
}

/// Keep the steps that have begun and aren't over: those come as rows once they are.
pub fn begin(begun: &mut Vec<Step>, items: &[Item]) {
    for item in items {
        match item {
            Item::Started(step) => begun.push(step.clone()),
            Item::Step(Step { id, .. }) | Item::Outcome { id, .. } | Item::Over(id) => begun.retain(|step| step.id != *id),
            _ => {}
        }
    }
}

/// The row with the step the agent is at, when it is in the middle of one: nothing was said since.
pub fn live(rows: &[Row]) -> Option<(usize, &Done)> {
    let (ix, row) = rows.iter().enumerate().rfind(|(_, row)| !matches!(row, Row::Files { .. }))?;
    let Row::Steps { steps, .. } = row else { return None };
    Some((ix, steps.iter().rfind(|done| done.went == Went::On)?))
}

/// That step in words: what the agent says a command is for says it best.
pub fn doing(step: &Step, folder: &Path) -> String {
    let what = step.file.as_ref().map_or_else(|| step.what.clone(), |file| short(file, folder));
    let described = step.detail.as_ref().is_some_and(|command| command.lines().next().map(str::trim) != Some(what.as_str()));
    if described { what } else { format!("{} {what}", step.now) }
}

/// How long something has taken: "8s", "1m 05s", "2h 03m".
pub fn took(seconds: u64) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match (h, m) {
        (0, 0) => format!("{s}s"),
        (0, _) => format!("{m}m {s:02}s"),
        _ => format!("{h}h {m:02}m"),
    }
}

/// A path as it is shown: from the folder the agent works in, when it is in there.
pub fn short(path: &Path, folder: &Path) -> String {
    match path.strip_prefix(folder) {
        Ok(rest) if !rest.as_os_str().is_empty() => rest.display().to_string(),
        _ => crate::paths::tildify(path, &crate::paths::home()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prompt(id: &str, parent: &str) -> Item {
        Item::Prompt { id: id.into(), parent: Some(parent.into()), text: id.into(), pictures: 0 }
    }
    fn reply(text: &str) -> Item {
        Item::Reply { text: text.into(), blocks: None }
    }
    fn step(id: &str, file: Option<&str>) -> Item {
        Item::Step(Step { id: id.into(), file: file.map(PathBuf::from), ..Default::default() })
    }
    fn went(id: &str, edits: Vec<Edit>) -> Item {
        Item::Outcome { id: id.into(), failed: false, edits }
    }
    fn edit(path: &str, line: u32, lines: Option<(usize, usize)>) -> Edit {
        Edit { path: path.into(), line: Some(line), lines, kind: Kind::Changed }
    }
    fn kinds(rows: &[Row]) -> String {
        rows.iter()
            .map(|row| match row {
                Row::Prompt { id, .. } => format!("p:{id} "),
                Row::Reply { text, .. } => format!("r:{text} "),
                Row::Steps { steps, .. } => format!("s{} ", steps.len()),
                Row::Files { files, .. } => format!("f{} ", files.len()),
                Row::Note(_) => "n ".into(),
            })
            .collect()
    }

    #[test]
    fn steps_between_two_replies_are_one_row() {
        let mut rows = vec![];
        assert_eq!(add(&mut rows, vec![prompt("a", "0"), reply("x"), step("1", None), step("2", None)]), (0, 0));
        assert_eq!(kinds(&rows), "p:a r:x s2 ");
        assert_eq!(add(&mut rows, vec![step("3", None)]).0, 2, "one more in the row it belongs to");
        assert_eq!(add(&mut rows, vec![reply("y"), step("4", None)]).0, 3);
        assert_eq!(kinds(&rows), "p:a r:x s3 r:y s1 ");
        assert_eq!(add(&mut rows, vec![went("2", vec![])]).0, 2, "how an earlier step went");
        assert_eq!(add(&mut rows, vec![went("none", vec![])]).0, 5, "one that isn't here changes nothing");
        assert_eq!(add(&mut rows, vec![]), (5, 0));
    }

    #[test]
    fn going_back_takes_what_came_after_away() {
        let mut rows = vec![];
        add(&mut rows, vec![prompt("a", "0"), reply("x"), prompt("b", "x"), reply("y"), prompt("c", "y")]);
        assert_eq!(add(&mut rows, vec![prompt("d", "x"), reply("z")]).0, 2);
        assert_eq!(kinds(&rows), "p:a r:x p:d r:z ");
        let first = |id: &str| Item::Prompt { id: id.into(), parent: None, text: id.into(), pictures: 0 };
        let mut rows = vec![];
        add(&mut rows, vec![first("a"), first("b")]);
        assert_eq!(rows.len(), 2, "with nothing before them they can't be told apart");
    }

    #[test]
    fn files_changed_with_their_edits_together() {
        let mut rows = vec![];
        add(&mut rows, (1..=5).map(|n| step(&n.to_string(), Some("/p/x.rs"))).collect());
        add(
            &mut rows,
            vec![went("1", vec![edit("/p/b.rs", 4, Some((2, 1)))]), went("2", vec![edit("/p/a.rs", 1, Some((9, 0))), edit("/p/b.rs", 30, Some((1, 5)))])],
        );
        add(&mut rows, vec![went("3", vec![]), Item::Outcome { id: "4".into(), failed: true, edits: vec![edit("/p/c.rs", 1, None)] }]);
        let file = |path: &str, line, lines| Changed { path: path.into(), line: Some(line), lines, kind: Kind::Changed };
        let files = [file("/p/b.rs", 30, Some((3, 6))), file("/p/a.rs", 1, Some((9, 0))), file("/p/c.rs", 1, None)];
        assert_eq!(changed(&rows), files, "a step may change some, or none, and fail after it did");
        assert_eq!((total(&files[..2]), total(&files)), (Some((12, 6)), None), "no total when a part of it isn't known");
        let Row::Steps { steps, .. } = &rows[0] else { panic!() };
        let ids = |open| shown(steps, open).map(|(ix, _)| ix).collect::<Vec<_>>();
        assert_eq!((ids(false), ids(true).len()), (vec![4], 5), "the last step");
        assert_eq!(shown(&steps[..3], false).count(), 3, "few are all shown");
        // Then formatted by a command, which doesn't say where.
        add(&mut rows, vec![went("5", vec![Edit { line: None, ..edit("/p/a.rs", 0, None) }])]);
        assert_eq!(changed(&rows)[1], file("/p/a.rs", 1, None), "where is kept, how much isn't known any more");
        let kind = |kinds: &[Kind]| {
            let edits = kinds.iter().map(|kind| Edit { kind: *kind, ..edit("/p/a", 1, None) }).collect();
            changed(&[Row::Steps { steps: vec![Done { step: Step::default(), went: Went::Well, edits }], open: false }])[0].kind
        };
        assert_eq!(kind(&[Kind::Created, Kind::Changed]), Kind::Created);
        assert_eq!(kind(&[Kind::Changed, Kind::Deleted]), Kind::Deleted);
        assert_eq!(kind(&[Kind::Deleted, Kind::Created]), Kind::Changed);
    }

    #[test]
    fn each_turn_ends_with_the_files_it_changed() {
        let a = || vec![edit("/p/a.rs", 1, Some((1, 0)))];
        let mut rows = vec![];
        add(&mut rows, vec![prompt("a", "0"), step("1", None)]);
        assert_eq!(add(&mut rows, vec![went("1", a())]).0, 1);
        assert_eq!(kinds(&rows), "p:a s1 f1 ");
        assert_eq!(add(&mut rows, vec![step("2", None)]).0, 1, "more steps go on in the same row, above the files");
        assert_eq!(add(&mut rows, vec![reply("x")]).0, 2, "and what is said goes above them too");
        assert_eq!(kinds(&rows), "p:a s2 r:x f1 ");
        assert!(!more_than_last(&rows));
        if let Some(Row::Files { open, .. }) = rows.last_mut() {
            *open = true;
        }
        assert_eq!(add(&mut rows, vec![prompt("b", "x"), reply("y")]).0, 3);
        assert_eq!(kinds(&rows), "p:a s2 r:x f1 p:b r:y ", "a turn that changed none has no list");
        assert!(matches!(rows[3], Row::Files { open: true, .. }) && more_than_last(&rows));
        // An agent in the background is done in a later turn than it was started in.
        add(&mut rows, vec![step("3", None), went("3", a())]);
        assert_eq!(add(&mut rows, vec![went("2", vec![edit("/p/b.rs", 1, None)])]).0, 1);
        assert_eq!(kinds(&rows), "p:a s2 r:x f2 p:b r:y s1 f1 ");
        assert!(matches!(rows[3], Row::Files { open: true, .. }) && more_than_last(&rows));
        assert_eq!(add(&mut rows, vec![]), (8, 0));
        // Taken back to the second prompt.
        assert_eq!(add(&mut rows, vec![prompt("c", "x")]).0, 4);
        assert_eq!(kinds(&rows), "p:a s2 r:x f2 p:c ");
    }

    #[test]
    fn taken_back_by_turns() {
        let mut rows = vec![];
        add(&mut rows, vec![prompt("a", "0"), reply("x"), prompt("b", "1"), step("1", None), went("1", vec![edit("/p/a", 1, None)]), prompt("c", "2")]);
        assert_eq!(kinds(&rows), "p:a r:x p:b s1 f1 p:c ");
        assert_eq!(add(&mut rows, vec![Item::Back(2)]).0, 2);
        assert_eq!(kinds(&rows), "p:a r:x ");
        // Before what is shown, and to where it is.
        assert_eq!(add(&mut rows, vec![Item::Back(5), Item::Back(0), reply("y")]).0, 2);
        assert_eq!(kinds(&rows), "p:a r:x r:y ");
    }

    #[test]
    fn steps_that_have_begun() {
        let start = |id: &str| Item::Started(Step { id: id.into(), ..Default::default() });
        let mut begun = vec![];
        let mut ids = |items: &[Item]| {
            begin(&mut begun, items);
            begun.iter().map(|step| step.id.clone()).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(ids(&[start("1"), start("2")]), "1 2");
        assert_eq!(ids(&[step("1", None), went("1", vec![]), start("3")]), "2 3");
        assert_eq!(ids(&[start("4"), went("4", vec![]), step("2", None), went("3", vec![])]), "");
        assert_eq!(ids(&[start("5"), start("6"), Item::Over("5".into())]), "6");
    }

    #[test]
    fn what_claude_is_at() {
        let folder = Path::new("/p");
        let mut rows = vec![];
        let read = Step { id: "1".into(), now: "Reading".into(), file: Some("/p/src/a.rs".into()), ..Default::default() };
        add(&mut rows, vec![prompt("a", "0"), Item::Step(read)]);
        let now = |rows: &[Row]| live(rows).map(|(ix, done)| (ix, doing(&done.step, folder)));
        assert_eq!(now(&rows), Some((1, "Reading src/a.rs".into())));
        add(&mut rows, vec![went("1", vec![edit("/p/a.rs", 1, None)])]);
        assert_eq!(now(&rows), None, "that is over");
        let run = |id: &str, what: &str| Step {
            id: id.into(),
            now: "Running".into(),
            what: what.into(),
            detail: Some("npm test\nnpm run x".into()),
            ..Default::default()
        };
        add(&mut rows, vec![Item::Step(run("2", "npm test"))]);
        assert_eq!(now(&rows), Some((1, "Running npm test".into())), "above the files changed");
        add(&mut rows, vec![Item::Step(run("3", "Check the tests"))]);
        assert_eq!(now(&rows), Some((1, "Check the tests".into())));
        add(&mut rows, vec![reply("x")]);
        assert_eq!(now(&rows), None, "one that was stopped, before what was said since");
        assert_eq!([8, 65, 7380].map(took), ["8s", "1m 05s", "2h 03m"]);
    }

    #[test]
    fn the_oldest_go_first() {
        let mut rows = vec![];
        add(&mut rows, (0..MOST).map(|n| reply(&n.to_string())).collect());
        assert_eq!(add(&mut rows, vec![reply("a"), reply("b")]), (MOST - 2, 2));
        assert!(rows.len() == MOST && kinds(&rows[..1]) == "r:2 ");
    }

    #[test]
    fn paths_from_the_folder_worked_in() {
        assert_eq!(short(Path::new("/p/src/a.rs"), Path::new("/p")), "src/a.rs");
        assert_eq!(short(Path::new("/q/a.rs"), Path::new("/p")), "/q/a.rs");
    }
}
