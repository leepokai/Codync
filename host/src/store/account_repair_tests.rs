use super::tests::{database_missing_account, temp_db};
use super::{DEVICE_ACCOUNT_REPAIR, Store};

#[test]
fn a_skipped_account_repair_survives_until_the_running_host_takes_it() {
    let db = database_missing_account();
    let s = Store::open(&db).unwrap();
    assert_eq!(s.kv_get(DEVICE_ACCOUNT_REPAIR).as_deref(), Some("1"), "the repair waits for the running host");
    drop(s);
    // `install` drops that store. The service's next open still has the marker.
    let s = Store::open(&db).unwrap();
    assert_eq!(s.devices().unwrap().len(), 1, "the column stays");
    assert!(s.take_device_account_repair().unwrap(), "the running host still sees the repair");
    assert!(!s.take_device_account_repair().unwrap(), "taking it once consumes the marker");
}

#[test]
fn a_new_database_has_no_device_account_repair_to_report() {
    let s = Store::open(&temp_db()).unwrap();
    assert!(!s.take_device_account_repair().unwrap());
}
