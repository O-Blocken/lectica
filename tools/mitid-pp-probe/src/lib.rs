//! Opt-in pre-production protocol drift probe for `mitid-auth`.
//!
//! Drives `mitid-auth`'s public `MitIdClient` API against MitID's public
//! pre-production test environment (`pp.mitid.dk`) using a caller-supplied
//! fictitious test identity. Never touches production MitID.

pub mod bootstrap;
pub mod error;
pub mod guard;
pub mod probe;
pub mod simulator;
