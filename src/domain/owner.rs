use std::path::{Path, PathBuf};

use thiserror::Error;
use uuid::Uuid;

use super::client::Client;

/// A native session is identified by its client, profile, and immutable thread UUID.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Owner {
    client: Client,
    profile: String,
    thread: Uuid,
}

/// Profile validation for a binding shared by the native CLI and the workflow store.
#[derive(Debug, Error)]
pub enum ProfileError {
    /// A relative profile would resolve differently after the service restarts.
    #[error("native owner profile must be an absolute path")]
    Relative,
    /// The registered profile cannot be represented in the store.
    #[error("native owner profile must be a UTF-8 path")]
    Encoding,
}

impl Owner {
    /// Bind a native thread to its explicit provider profile.
    pub fn new(client: Client, profile: PathBuf, thread: Uuid) -> Result<Self, ProfileError> {
        if !profile.is_absolute() {
            return Err(ProfileError::Relative);
        }
        let profile = profile
            .into_os_string()
            .into_string()
            .map_err(|_| ProfileError::Encoding)?;
        Ok(Self {
            client,
            profile,
            thread,
        })
    }
    /// The client that runs this session, which selects the adapter that delivers to it.
    pub fn client(&self) -> Client {
        self.client
    }
    /// Identify the native account directory for operations on this thread.
    pub fn profile(&self) -> &Path {
        Path::new(&self.profile)
    }
    /// Borrow the exact UTF-8 path used by the storage protocol.
    pub(crate) fn profile_str(&self) -> &str {
        &self.profile
    }
    /// Identify the exact native conversation.
    pub fn thread(&self) -> Uuid {
        self.thread
    }
}
