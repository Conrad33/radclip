//! The Up next list's order and what plays next.

use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq)]
pub struct VideoFile {
    pub name: String,
    pub path: String,
    pub size: u64,
    /// modified, ms since 1970
    pub mtime: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Sort {
    #[default]
    Name,
    New,
    Old,
}

impl Sort {
    pub const ALL: [(Sort, &'static str); 3] = [(Sort::Name, "Name"), (Sort::New, "Newest first"), (Sort::Old, "Oldest first")];
    /// A saved sort, else by name.
    pub fn parse(s: &str) -> Sort {
        match s {
            "new" => Sort::New,
            "old" => Sort::Old,
            _ => Sort::Name,
        }
    }
    pub fn key(self) -> &'static str {
        ["name", "new", "old"][self as usize]
    }
    pub fn label(self) -> &'static str {
        Self::ALL[self as usize].1
    }
}

/// Sorts by name in Explorer's natural order (2 before 10, any case), or by date.
pub fn sort_files(files: &mut [VideoFile], sort: Sort) {
    match sort {
        Sort::New => files.sort_by(|a, b| b.mtime.total_cmp(&a.mtime)),
        Sort::Old => files.sort_by(|a, b| a.mtime.total_cmp(&b.mtime)),
        Sort::Name => {
            let key = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
            files.sort_by_cached_key(|f| NameKey(key(&f.name)));
        }
    }
}

#[derive(PartialEq, Eq)]
struct NameKey(Vec<u16>);
impl PartialOrd for NameKey {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for NameKey {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        // SAFETY: both strings end in a null.
        unsafe { windows::Win32::UI::Shell::StrCmpLogicalW(windows::core::PCWSTR(self.0.as_ptr()), windows::core::PCWSTR(o.0.as_ptr())) }
            .cmp(&0)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct NextOpts {
    pub shuffle: bool,
    pub auto: bool,
    pub loop_all: bool,
    /// skipped by hand, not the end of a video
    pub manual: bool,
}

/// The video to play after `idx`, and the paths already played this shuffle round when a new round
/// started. Shuffle picks at random among files not yet played; when all have been, a new round starts
/// if looping or skipping by hand, else playback stops. `random` gives a number from 0 up to n.
pub fn next_index(
    files: &[VideoFile],
    idx: usize,
    o: NextOpts,
    seen: &HashSet<String>,
    random: impl Fn(usize) -> usize,
) -> (Option<usize>, Option<HashSet<String>>) {
    if idx >= files.len() {
        return (None, None);
    }
    if !o.shuffle {
        let n = if idx + 1 < files.len() { Some(idx + 1) } else { (o.auto && o.loop_all).then_some(0) };
        return (n, None);
    }
    let others = || (0..files.len()).filter(|i| *i != idx);
    let pool: Vec<usize> = others().filter(|i| !seen.contains(&files[*i].path)).collect();
    if !pool.is_empty() {
        return (Some(pool[random(pool.len())]), None);
    }
    if !o.manual && !o.loop_all {
        return (None, None);
    }
    let fresh = Some(HashSet::from([files[idx].path.clone()]));
    let pool: Vec<usize> = others().collect();
    if pool.is_empty() {
        return (o.loop_all.then_some(idx), fresh);
    }
    (Some(pool[random(pool.len())]), fresh)
}

/// The video to go back to: the previously played file when shuffling, else the one above.
pub fn prev_index(files: &[VideoFile], idx: Option<usize>, shuffle: bool, hist: &[String]) -> Option<usize> {
    if shuffle
        && hist.len() > 1
        && let Some(j) = files.iter().position(|f| f.path == hist[hist.len() - 2])
    {
        return Some(j);
    }
    idx?.checked_sub(1)
}

/// Adds a visit to the history Previous goes back through. Going to the one before the current one
/// counts as going back (it's taken off); at most 200 are kept.
pub fn visit(hist: &mut Vec<String>, path: &str) {
    if hist.len() > 1 && hist[hist.len() - 2] == path {
        hist.pop();
    } else if hist.last().is_none_or(|l| l != path) {
        hist.push(path.into());
    }
    if hist.len() > 200 {
        hist.drain(..hist.len() - 200);
    }
}

/// The places of the videos whose names contain the search (any case).
pub fn search(files: &[VideoFile], q: &str) -> Vec<usize> {
    let q = q.trim().to_lowercase();
    (0..files.len()).filter(|i| q.is_empty() || files[*i].name.to_lowercase().contains(&q)).collect()
}

fn videos(n: usize) -> String {
    format!("{n} video{}", if n == 1 { "" } else { "s" })
}

/// The line under the list's title; true when it's the open video's place, shown after the folder path.
pub fn count_text(total: usize, idx: Option<usize>, q: &str, shown: usize) -> (String, bool) {
    if total == 0 {
        return ("No folder open".into(), false);
    }
    if !q.trim().is_empty() {
        return (format!("{shown} of {total}"), false);
    }
    idx.map_or_else(|| (videos(total), false), |i| (format!("{} / {total}", i + 1), true))
}

pub fn search_hint(total: usize) -> String {
    if total == 0 { "Search videos".into() } else { format!("Search {}", videos(total)) }
}

/// The list positions from c outwards (after, then before): the order thumbnails are made in.
pub fn nearest_first(c: usize, n: usize) -> impl Iterator<Item = usize> {
    (0..n).flat_map(move |d| [Some(c + d), if d > 0 { c.checked_sub(d) } else { None }]).flatten().filter(move |i| *i < n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(name: &str, mtime: f64) -> VideoFile {
        VideoFile { name: name.into(), path: format!("C:/v/{name}"), size: 1, mtime }
    }
    fn abc() -> Vec<VideoFile> {
        vec![f("a", 1.), f("b", 2.), f("c", 3.)]
    }
    const O: NextOpts = NextOpts { shuffle: false, auto: true, loop_all: false, manual: false };

    #[test]
    fn sorting() {
        let mut v = vec![f("clip 10.mp4", 2.), f("Clip 2.mp4", 3.), f("a.mp4", 1.)];
        let names = |v: &[VideoFile]| v.iter().map(|f| f.name.clone()).collect::<Vec<_>>();
        sort_files(&mut v, Sort::Name);
        assert_eq!(names(&v), ["a.mp4", "Clip 2.mp4", "clip 10.mp4"]);
        sort_files(&mut v, Sort::New);
        assert_eq!(names(&v), ["Clip 2.mp4", "clip 10.mp4", "a.mp4"]);
        assert_eq!((Sort::parse("old").label(), Sort::parse("x").key()), ("Oldest first", "name"));
    }

    #[test]
    fn next_in_order() {
        let (v, s) = (abc(), HashSet::new());
        let n = |i, o| next_index(&v, i, o, &s, |_| 0).0;
        assert_eq!(n(0, O), Some(1));
        assert_eq!(n(2, O), None);
        assert_eq!(n(2, NextOpts { loop_all: true, ..O }), Some(0));
        assert_eq!(n(2, NextOpts { loop_all: true, auto: false, ..O }), None);
    }

    #[test]
    fn next_shuffled() {
        let v = abc();
        let o = NextOpts { shuffle: true, ..O };
        let seen = |p: &[&str]| p.iter().map(|x| format!("C:/v/{x}")).collect::<HashSet<_>>();
        assert_eq!(next_index(&v, 0, o, &seen(&["a", "b"]), |_| 0).0, Some(2));
        let all = seen(&["a", "b", "c"]);
        assert_eq!(next_index(&v, 0, o, &all, |_| 0).0, None);
        assert_eq!(next_index(&v, 0, NextOpts { manual: true, ..o }, &all, |_| 0), (Some(1), Some(seen(&["a"]))));
        assert_eq!(next_index(&v[..1], 0, NextOpts { loop_all: true, ..o }, &all, |_| 0).0, Some(0));
    }

    #[test]
    fn going_back() {
        let v = abc();
        let h = |p: &[&str]| p.iter().map(|x| format!("C:/v/{x}")).collect::<Vec<_>>();
        assert_eq!((prev_index(&v, Some(2), false, &[]), prev_index(&v, Some(0), false, &[])), (Some(1), None));
        assert_eq!(prev_index(&v, Some(1), true, &h(&["c", "b"])), Some(2));
        assert_eq!(prev_index(&v, Some(1), true, &h(&["gone", "b"])), Some(0));
        let mut hist = vec![];
        for p in ["a", "b", "c", "c", "b"] {
            visit(&mut hist, p);
        }
        assert_eq!(hist, ["a", "b"]);
    }

    #[test]
    fn list_text() {
        let v = vec![f("Alpha.mp4", 0.), f("beta.mp4", 0.), f("ALPHABET.mkv", 0.)];
        assert_eq!((search(&v, " alpha "), search(&v, "zzz")), (vec![0, 2], vec![]));
        assert_eq!(count_text(12, Some(3), "ab", 2), ("2 of 12".into(), false));
        assert_eq!(count_text(12, Some(3), "", 12), ("4 / 12".into(), true));
        assert_eq!(count_text(1, None, " ", 1).0, "1 video");
        assert_eq!(search_hint(30), "Search 30 videos");
        assert_eq!(nearest_first(1, 4).collect::<Vec<_>>(), [1, 2, 0, 3]);
    }
}
