//! A parsed literal before it is bound to an RDF version's model.

use iri_rfc3987::Iri;
use rdf_structural_model::{
    BaseDirection, LanguageTag, Literal, LiteralFacets, LiteralMetadata, RDF_DIR_LANG_STRING,
    RDF_LANG_STRING, Rdf11Literal, XSD_STRING,
};

use crate::{LineError, SyntaxError};

/// The datatype IRIs implied by literal syntax, parsed once per document.
pub(crate) struct ImpliedDatatypes {
    string: Iri<&'static str>,
    lang_string: Iri<&'static str>,
    dir_lang_string: Iri<&'static str>,
}

impl ImpliedDatatypes {
    pub(crate) fn new() -> Self {
        let parse = |value| Iri::parse(value).expect("built-in datatype IRI is valid");
        Self {
            string: parse(XSD_STRING),
            lang_string: parse(RDF_LANG_STRING),
            dir_lang_string: parse(RDF_DIR_LANG_STRING),
        }
    }
}

/// A literal's lexical form and annotation, borrowed from its record.
pub(crate) enum LiteralParts<'a> {
    String(&'a str),
    Typed(&'a str, Iri<&'a str>),
    Language(&'a str, LanguageTag<&'a str>),
    Directional(&'a str, LanguageTag<&'a str>, BaseDirection),
}

impl<'a> LiteralParts<'a> {
    fn into_metadata(self, datatypes: &ImpliedDatatypes) -> (&'a str, LiteralMetadata<&'a str>) {
        match self {
            Self::String(value) => (
                value,
                LiteralMetadata::new(datatypes.string, LiteralFacets::None),
            ),
            Self::Typed(value, datatype) => {
                (value, LiteralMetadata::new(datatype, LiteralFacets::None))
            }
            Self::Language(value, language) => (
                value,
                LiteralMetadata::new(datatypes.lang_string, LiteralFacets::Language(language)),
            ),
            Self::Directional(value, language, direction) => (
                value,
                LiteralMetadata::new(
                    datatypes.dir_lang_string,
                    LiteralFacets::Directional {
                        language,
                        direction,
                    },
                ),
            ),
        }
    }

    pub(crate) fn into_rdf11(
        self,
        datatypes: &ImpliedDatatypes,
    ) -> Result<Rdf11Literal<&'a str>, LineError> {
        let (value, metadata) = self.into_metadata(datatypes);
        Rdf11Literal::try_new(value, metadata).map_err(|_| SyntaxError::LanguageDatatype.into())
    }

    pub(crate) fn into_rdf12(
        self,
        datatypes: &ImpliedDatatypes,
    ) -> Result<Literal<&'a str>, LineError> {
        let (value, metadata) = self.into_metadata(datatypes);
        Literal::try_new(value, metadata).map_err(|_| SyntaxError::LanguageDatatype.into())
    }
}
