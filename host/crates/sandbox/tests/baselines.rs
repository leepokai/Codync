//! Locked paths snapshotted by runs that overlap (several sandboxed agents at once) share one baseline.
#![cfg(unix)]

use codync_sandbox::{Error, Restored, Snapshot};
use std::fs;
use std::path::{Path, PathBuf};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("codync-sandbox-baselines-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch folder");
    dir.canonicalize().expect("scratch folder")
}

fn failed_settings_restore(dir: &Path) -> (PathBuf, Snapshot, Snapshot) {
    let root = dir.join("workspace");
    fs::create_dir(&root).expect("create the writable root");
    let settings = root.join("settings.json");
    fs::write(&settings, "original").expect("write the original settings");
    let snapshot = Snapshot::take(std::slice::from_ref(&settings), &[dir.to_path_buf(), root.clone()])
        .expect("snapshot the original settings");
    fs::remove_dir_all(&root).expect("remove the writable root so restore cannot open it");
    let (restored, retry) = snapshot.restore_with_retry();
    assert_eq!(restored, Restored { put_back: vec![], failed: vec![settings.clone()] });
    assert!(!retry.is_empty());
    (settings, snapshot, retry)
}

#[test]
fn a_later_run_restores_the_users_repair_not_a_retry_only_baseline() {
    let dir = scratch("repair-between-runs");
    let (settings, first, retry) = failed_settings_restore(&dir);
    drop(first);
    fs::create_dir(dir.join("workspace")).unwrap();
    fs::write(&settings, "repaired").unwrap();

    let paths = std::slice::from_ref(&settings);
    let writable = std::slice::from_ref(&dir);
    let second = Snapshot::take(paths, writable).unwrap();
    fs::write(&settings, "changed by the second run").unwrap();
    assert_eq!(second.restore().put_back, paths);
    assert_eq!(fs::read_to_string(&settings).unwrap(), "repaired");

    fs::remove_file(&settings).unwrap();
    let (restored, further_retry) = retry.restore_with_retry();
    assert!(restored.is_empty());
    assert!(further_retry.is_empty());
    assert!(!settings.exists());
    drop(retry);

    let third = Snapshot::take(paths, writable).unwrap();
    drop(second);
    assert_eq!(third.restore().put_back, paths);
    assert_eq!(fs::read_to_string(&settings).unwrap(), "repaired");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn each_path_keeps_its_active_or_unchanged_baseline_independently() {
    let dir = scratch("mixed");
    let roots = [dir.join("repaired"), dir.join("unchanged"), dir.join("active")];
    let paths = roots.each_ref().map(|root| root.join("settings.json"));
    for (root, path) in roots.iter().zip(&paths) {
        fs::create_dir(root).unwrap();
        fs::write(path, "original").unwrap();
    }
    let first = Snapshot::take(&paths, &roots).unwrap();
    for root in &roots {
        fs::remove_dir_all(root).unwrap();
    }
    let (restored, retry) = first.restore_with_retry();
    assert_eq!(restored.failed, paths);
    let overlapping = Snapshot::take(&paths[2..], &roots).unwrap();
    drop(first);

    for root in &roots {
        fs::create_dir(root).unwrap();
    }
    fs::write(&paths[0], "user repair").unwrap();
    fs::write(&paths[2], "write while active").unwrap();
    let next = Snapshot::take(&paths, &roots).unwrap();
    drop(overlapping);

    fs::remove_file(&paths[0]).unwrap();
    assert_eq!(retry.restore().put_back, paths[1..2]);
    assert_eq!(fs::read_to_string(&paths[1]).unwrap(), "original");
    drop(retry);
    assert_eq!(next.restore().put_back, vec![paths[0].clone(), paths[2].clone()]);
    assert_eq!(fs::read_to_string(&paths[0]).unwrap(), "user repair");
    assert_eq!(fs::read_to_string(&paths[2]).unwrap(), "original");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_oversized_launch_does_not_replace_a_renewed_retry_baseline() {
    let dir = scratch("retry-budget");
    let (settings, first, retry) = failed_settings_restore(&dir);
    drop(first);
    let (restored, renewed) = retry.restore_with_retry();
    assert_eq!(restored.failed, vec![settings.clone()]);
    assert!(!renewed.is_empty());
    drop(retry);

    fs::create_dir(dir.join("workspace")).unwrap();
    let other = dir.join("other");
    for path in [&settings, &other] {
        fs::File::create(path).unwrap().set_len(9 << 20).unwrap();
    }
    let writable = std::slice::from_ref(&dir);
    let result = Snapshot::take(&[settings.clone(), other.clone()], writable);
    assert!(matches!(result, Err(Error::LockedTooLarge(path)) if path == other));

    fs::remove_file(&settings).unwrap();
    let paths = std::slice::from_ref(&settings);
    let next = Snapshot::take(paths, writable).unwrap();
    assert_eq!(renewed.restore().put_back, paths);
    drop(renewed);
    assert_eq!(fs::read_to_string(&settings).unwrap(), "original");

    fs::write(&settings, "still active").unwrap();
    let overlapping = Snapshot::take(paths, writable).unwrap();
    drop(next);
    assert_eq!(overlapping.restore().put_back, paths);
    assert_eq!(fs::read_to_string(&settings).unwrap(), "original");
    drop(overlapping);

    fs::write(&settings, "new user edit").unwrap();
    let fresh = Snapshot::take(paths, writable).unwrap();
    assert!(fresh.restore().is_empty());
    fs::remove_dir_all(&dir).unwrap();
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
