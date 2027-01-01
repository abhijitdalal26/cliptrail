//! Original adapter for the small API surface used by this workspace.
//! Requires std on all targets. No upstream hashing code is included.
pub mod fast {
    pub use std::collections::hash_map::RandomState;
}
pub use std::collections::HashMap;
