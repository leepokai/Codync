//! Locked paths snapshotted by runs that overlap (several sandboxed agents at once) share one baseline.
#![cfg(unix)]

use codync_sandbox::Snapshot;
use std::fs;
use std::path::PathBuf;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("codync-sandbox-baselines-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch folder");
    dir.canonicalize().expect("scratch folder")
}

#[test]
fn overlapping_runs_share_one_baseline_so_neither_restore_puts_a_write_back() {
    let dir = scratch("overlap");
    let settings = dir.join("settings.json");
    fs::write(&settings, "user").unwrap();
    let paths = [settings.clone()];
    for first_ends_first in [true, false] {
        let first = Snapshot::take(&paths, std::slice::from_ref(&dir)).unwrap();
        fs::write(&settings, "changed by the first run").unwrap();
        // A second run starts while the first's change is there: it must not take that change as its baseline.
        let second = Snapshot::take(&paths, std::slice::from_ref(&dir)).unwrap();
        let (a, b) = if first_ends_first { (first, second) } else { (second, first) };
        assert_eq!(a.restore().put_back, vec![settings.clone()]);
        drop(a);
        assert_eq!(fs::read_to_string(&settings).unwrap(), "user");
        assert_eq!(b.restore().put_back, Vec::<PathBuf>::new(), "the other run finds nothing to put back");
        assert_eq!(fs::read_to_string(&settings).unwrap(), "user");
        drop(b);
    }
    // Once no run holds it, the next run copies the path as it is then.
    fs::write(&settings, "edited between runs").unwrap();
    let later = Snapshot::take(&paths, std::slice::from_ref(&dir)).unwrap();
    fs::write(&settings, "changed").unwrap();
    later.restore();
    assert_eq!(fs::read_to_string(&settings).unwrap(), "edited between runs");
    drop(later);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_baseline_taken_over_from_a_live_run_counts_toward_the_size_limit() {
    let dir = scratch("budget");
    let (big, other) = (dir.join("big"), dir.join("other"));
    fs::write(&big, vec![b'a'; 9 << 20]).unwrap();
    fs::write(&other, vec![b'b'; 9 << 20]).unwrap();
    let first = Snapshot::take(std::slice::from_ref(&big), std::slice::from_ref(&dir)).unwrap();
    // 9 MB reused plus 9 MB copied is past the 16 MB a snapshot may hold, as if both were copied.
    assert!(Snapshot::take(&[big.clone(), other.clone()], std::slice::from_ref(&dir)).is_err());
    drop(first);
    fs::remove_dir_all(&dir).unwrap();
}
