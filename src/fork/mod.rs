//! Carl's fork: everything not in upstream lives under this module, so
//! `git pull upstream main` only ever has to merge the few one-line hooks
//! listed in docs/FORK.md.

/// The fork's binary is built from source and must never be replaced by an
/// upstream release, so the self-updater stays off.
pub const NO_SELF_UPDATE: bool = true;
