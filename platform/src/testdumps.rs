//! Which of the phone's recordings the tests read. `$PVRSP/hybrid/shadow1/out` grows with every run on the phone: tests that walk all of it grow slower, and turn red by data nobody
//! has looked at. They read the list `tests/recorded-dumps.txt` (names of folders alone; the recordings are iOS's data and never in git), and new ones come onto it by a commit. How many
//! are on disk and not on the list is said at every run; `SMELT_DUMPS=all` (`tests/long-run.sh`) names them and reads them too.
use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};

const LIST: &str = include_str!("../tests/recorded-dumps.txt");

/// `SMELT_DUMPS=all`: everything there is, not the list.
pub(crate) fn whole() -> bool {
    match std::env::var("SMELT_DUMPS").as_deref() {
        Err(_) | Ok("") => false,
        Ok("all") => true,
        Ok(x) => panic!("SMELT_DUMPS={x}: only `all` is known"),
    }
}

/// The folder of the runs' recordings, where there is one.
pub(crate) fn out() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var("PVRSP").ok()?).join("hybrid/shadow1/out")).filter(|d| d.is_dir())
}

/// The names listed for `what`, each a folder in `dir`: a listed recording that is gone is a failure, not less to test.
pub(crate) fn listed(what: &str, dir: &Path) -> Vec<String> {
    let v: Vec<String> = LIST.lines().filter_map(|l| l.split_once(' ')).filter(|l| l.0 == what).map(|l| l.1.trim().to_owned()).collect();
    assert!(!v.is_empty() && v.iter().collect::<BTreeSet<_>>().len() == v.len(), "tests/recorded-dumps.txt has nothing for {what}, or a name twice");
    let gone: Vec<_> = v.iter().filter(|n| !dir.join(n).is_dir()).collect();
    assert!(gone.is_empty(), "listed for {what} in tests/recorded-dumps.txt and not in {}: {gone:?}", dir.display());
    v
}

/// Every recording of every run by name, sorted.
pub(crate) fn on_disk(out: &Path) -> Vec<String> {
    let list = |d: PathBuf| { let mut v: Vec<_> = std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.file_name().into_string().unwrap()).collect(); v.sort(); v };
    list(out.to_owned()).iter().flat_map(|run| list(out.join(run).join("smelt-ui")).into_iter().map(move |p| format!("{run}/smelt-ui/{p}"))).collect()
}

/// Says which recordings a test could read and the list has not. Past the test's output, which cargo shows of a red test alone: this is for a green one.
pub(crate) fn not_listed(what: &str, new: &[String]) {
    if new.is_empty() { return }
    let names = if whole() { new.iter().map(|n| format!("\n{what} {n}")).collect() } else { format!(" (the first: {}); tests/long-run.sh reads and names them", new[0]) };
    let _ = writeln!(std::io::stderr(), "RECORDINGS: {} on disk are not in tests/recorded-dumps.txt for {what}{names}", new.len());
}
