//! Clipped tree over the archive. No model call. Nothing here is injected
//! into the RAM prompt. Flag off: callers pass `enabled: false` and this
//! module does not create `memory/tree/`.

mod store;

pub(crate) use store::{wake, zoom};

#[cfg(test)]
mod tests;
