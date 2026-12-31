use std::{fs::File, io, os::unix::fs::MetadataExt as _};

pub(super) fn links(file: &File) -> io::Result<u64> {
    Ok(file.metadata()?.nlink())
}
