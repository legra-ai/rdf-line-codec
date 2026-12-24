//! What a reader keeps beside the statement it parses.

use rdf_structural_model::DatatypeOrigin;

use crate::iri_anchor::IriAnchor;

/// State that outlives a record, and facts about the record parsed last
/// that its values do not carry.
#[derive(Default)]
pub(crate) struct Beside {
    pub(crate) anchor: IriAnchor,
    /// How the literal of the last statement got its datatype; `None`
    /// without a literal.
    pub(crate) datatype: Option<DatatypeOrigin>,
}
