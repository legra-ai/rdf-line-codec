//! A statement with what its values do not tell.

use rdf_structural_model::DatatypeOrigin;

/// A statement lent by [`LineReader`](crate::LineReader), valid until the
/// next pull.
#[derive(Clone, Debug)]
pub struct LentStatement<T> {
    statement: T,
    datatype: Option<DatatypeOrigin>,
}

impl<T> LentStatement<T> {
    pub(crate) const fn new(statement: T, datatype: Option<DatatypeOrigin>) -> Self {
        Self {
            statement,
            datatype,
        }
    }

    /// The triple or quad.
    pub const fn statement(&self) -> &T {
        &self.statement
    }

    /// The triple or quad, without the rest.
    pub fn into_statement(self) -> T {
        self.statement
    }

    /// Whether the document wrote the datatype of the statement's literal, as
    /// in `"a"^^<http://www.w3.org/2001/XMLSchema#string>`, or the syntax
    /// implied it, as in `"a"` and `"a"@en`. `None` without a literal.
    ///
    /// The literal is the object, or the object of the innermost triple term:
    /// RDF has no other place for one, so a statement has one at most.
    pub const fn datatype_origin(&self) -> Option<DatatypeOrigin> {
        self.datatype
    }
}
