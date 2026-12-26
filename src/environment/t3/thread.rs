//! Identify a T3 Code thread independently of the client running in it.

pub(crate) fn is_current() -> bool {
    std::env::var_os("T3CODE_THREAD_ID").is_some_and(|id| !id.is_empty())
}
