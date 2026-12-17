//! A parsed literal before it is bound to an RDF version's model.

use iri_rfc3987::Iri;
use rdf_structural_model::{BaseDirection, LanguageTag, Literal, Rdf11Literal};

use crate::LineError;

pub(crate) enum LiteralParts {
    String(String),
    Typed(String, Iri<String>),
    Language(String, LanguageTag),
    Directional(String, LanguageTag, BaseDirection),
}

impl LiteralParts {
    pub(crate) fn into_rdf11(self) -> Result<Rdf11Literal, LineError> {
        match self {
            Self::String(value) => Ok(Rdf11Literal::string(value)),
            Self::Typed(value, datatype) => {
                Rdf11Literal::typed(value, datatype).map_err(|_| LineError::Syntax)
            }
            Self::Language(value, language) => Ok(Rdf11Literal::language_tagged(value, language)),
            Self::Directional(..) => Err(LineError::Syntax),
        }
    }

    pub(crate) fn into_rdf12(self) -> Result<Literal, LineError> {
        match self {
            Self::String(value) => Ok(Literal::string(value)),
            Self::Typed(value, datatype) => {
                Literal::typed(value, datatype).map_err(|_| LineError::Syntax)
            }
            Self::Language(value, language) => Ok(Literal::language_tagged(value, language)),
            Self::Directional(value, language, direction) => {
                Ok(Literal::directional(value, language, direction))
            }
        }
    }
}
