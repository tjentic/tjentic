//! Cases that need the real clients at the versions `clients.toml` pins, started in print mode
//! or a terminal against a loopback model, each in a scratch profile. A plain `cargo test` skips them, since
//! they're ignored. CI's native jobs install the pinned clients and run one area each, under
//! `main`'s check names:
//!
//! ```sh
//! cargo test --locked --test it -- --ignored native::delivery::   # Native standards delivery
//! cargo test --locked --test it -- --ignored native::recovery::   # Native session recovery
//! cargo test --locked --test it -- --ignored native::items::      # Native item creation
//! ```

mod client;
mod delivery;
mod items;
mod model;
mod plugins;
mod profile;
mod recovery;
