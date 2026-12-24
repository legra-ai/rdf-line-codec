//! How deep triple terms may nest.

/// The levels of triple terms that a caller may allow at most.
///
/// Triple terms own their parts, so copying, comparing and dropping them
/// takes stack for every level. Unoptimized code copies about 290 levels on
/// a thread with a 2 MiB stack.
pub(crate) const MAX_NESTING: usize = 128;
