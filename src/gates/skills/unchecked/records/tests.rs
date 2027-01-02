use super::*;
use crate::domain::{forge::Oid, standards::step::Written};

fn content(path: &str, blob: char) -> Content {
    let blob = Oid::parse(&blob.to_string().repeat(40)).unwrap();
    let written = Written::new(path.to_owned(), false, String::new());
    Content::new(written, blob)
}

fn skills(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn each_shipment_of_one_content_is_read_back_and_no_other_content_s() {
    let state = tempfile::tempdir().unwrap();
    let records = Records::of(state.path());
    let report = content("src/report.rs", 'a');

    assert_eq!(records.shipments(&report).unwrap(), Vec::new());
    records
        .add(
            &[report.clone(), content("README.md", 'b')],
            &skills(&["rust:naming", "dev:comments"]),
        )
        .unwrap();
    records
        .add(std::slice::from_ref(&report), &skills(&[]))
        .unwrap();

    assert_eq!(
        Records::of(state.path()).shipments(&report).unwrap(),
        [skills(&["dev:comments", "rust:naming"]), skills(&[])]
    );
    for other in [content("src/report.rs", 'b'), content("src/other.rs", 'a')] {
        assert_eq!(records.shipments(&other).unwrap(), Vec::new(), "{other:?}");
    }
}

#[test]
fn a_record_untouched_for_ninety_days_goes_once_a_day() {
    let state = tempfile::tempdir().unwrap();
    let records = Records::of(state.path());
    let (old, new) = (content("old.rs", 'a'), content("new.rs", 'b'));
    let date = |file: &Path, age| {
        let file = File::options().append(true).open(file).unwrap();
        file.set_modified(SystemTime::now() - age).unwrap();
    };
    let day = Duration::from_hours(24);
    records
        .add(&[old.clone(), new.clone()], &skills(&["a:b"]))
        .unwrap();
    date(&records.file(&old), 91 * day);

    records
        .add(std::slice::from_ref(&new), &skills(&[]))
        .unwrap();
    assert_eq!(records.shipments(&old).unwrap().len(), 1, "swept today");

    date(&records.folder.join("swept"), 2 * day);
    records
        .add(std::slice::from_ref(&new), &skills(&[]))
        .unwrap();
    assert_eq!(records.shipments(&old).unwrap(), Vec::new());
    assert_eq!(records.shipments(&new).unwrap().len(), 2);
}
