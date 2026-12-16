use chrono::{Duration, Utc};
use tempfile::TempDir;
use tj::sqlite::Store;

const PROFILE: &str = "/home/someone/.codex";
const FOLDER: &str = "/work/widget";

#[test]
fn a_folder_tj_never_asked_about_has_no_answer() {
    let state = TempDir::new().unwrap();
    let mut store = Store::open(state.path()).unwrap();

    assert_eq!(store.trust(PROFILE, FOLDER).unwrap(), None);
}

#[test]
fn the_latest_answer_replaces_the_earlier_one_for_that_profile_only() {
    let state = TempDir::new().unwrap();
    let mut store = Store::open(state.path()).unwrap();
    let now = Utc::now();

    store.record_trust(PROFILE, FOLDER, false, now).unwrap();
    store
        .record_trust(PROFILE, FOLDER, true, now + Duration::seconds(1))
        .unwrap();

    assert_eq!(store.trust(PROFILE, FOLDER).unwrap(), Some(true));
    assert_eq!(store.trust("/elsewhere/.codex", FOLDER).unwrap(), None);
}
