use mongodb::options::{Collation, CollationStrength};

/// Case-insensitive, accent-sensitive comparison.
/// Shared by the index and name lookups so they always agree.
pub fn name_collation() -> Collation {
    Collation::builder()
        .locale("en")
        .strength(CollationStrength::Secondary)
        .build()
}
