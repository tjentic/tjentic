use super::*;
use crate::domain::standards::{coverage::Keys, step::Written};

fn writes(path: &str) -> Example {
    Example::Step {
        said: format!("writing {path}"),
        step: Step::new([Written::new(path.to_owned(), false, String::new())], []),
    }
}

fn covers(glob: &str) -> Coverage {
    Coverage::parse(Keys {
        files: vec![glob.to_owned()],
        ..Keys::default()
    })
    .unwrap()
}

#[test]
fn a_proof_holds_when_the_keys_bring_the_one_and_not_the_other() {
    let proof = Proof::new(writes("tides.csv"), writes("prices.csv"));

    assert_eq!(proof.test(&covers("tides.csv")), Ok(()));
    assert_eq!(
        proof.test(&covers("waves.csv")),
        Err(Mismatch::Missed("writing tides.csv".to_owned()))
    );
    assert_eq!(
        proof.test(&covers("*.csv")),
        Err(Mismatch::TooWide("writing prices.csv".to_owned()))
    );
}

#[test]
fn a_message_can_be_the_proof_of_a_phrase() {
    let coverage = Coverage::parse(Keys {
        phrases: vec!["high tide".to_owned()],
        ..Keys::default()
    })
    .unwrap();
    let message = |text: &str| Example::Message(text.to_owned());

    let proof = Proof::new(message("When is high tide?"), message("What is high?"));

    assert_eq!(proof.test(&coverage), Ok(()));
}
