/// Claude's record of its own installs, which holds the personal layer's plugins of other
/// marketplaces.
pub(crate) mod claude;
/// What the examples in that format mean.
pub mod example;
/// What in a publisher's plugins breaks the format skills say when they load in.
pub mod format;
/// The plugin marketplace's manifest.
pub mod marketplace;
/// Each plugin revision's tree on disk.
pub mod revisions;
/// The pins and the plugin copies, as a session or a command reaches them.
pub mod upstream;
