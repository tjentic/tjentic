//! The app's stdio peer. The installed tj owns every access to the store.
use display_full_error::DisplayFullErrorExt as _;
use std::process::ExitCode;

fn main() -> ExitCode {
    match tj::agents::relay::run() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("tj: {}", error.display_full());
            ExitCode::FAILURE
        }
    }
}
