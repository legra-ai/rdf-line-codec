//! The IRIs that later IRIs of a document are parsed beside.

use iri_rfc3987::{Iri, IriRef};

use crate::{LineError, SyntaxError};

/// Remembers the last IRIs with distinct schemes and authorities, so that
/// an IRI that shares its scheme and authority with one of them — nearly
/// every IRI of a typical document — is validated only from its path on.
///
/// Two are kept because documents commonly interleave the authority of
/// their own resources with that of a vocabulary, such as XML Schema
/// datatypes.
#[derive(Default)]
pub(crate) struct IriAnchor {
    // bounded: `SLOTS` entries, the most recently used first.
    known: [Option<Iri<String>>; Self::SLOTS],
}

impl IriAnchor {
    const SLOTS: usize = 2;

    pub(crate) fn parse<'a>(&mut self, text: &'a str) -> Result<Iri<&'a str>, LineError> {
        let slot = self.known.iter().position(|known| {
            known
                .as_ref()
                .is_some_and(|known| text.starts_with(known.before_path()))
        });
        let iri = match slot.and_then(|slot| self.known[slot].as_ref()) {
            Some(known) => known.parse_sibling(text),
            None => Iri::parse(text),
        }
        .map_err(|_| Self::refusal(text))?;
        match slot {
            Some(slot)
                if self.known[slot]
                    .as_ref()
                    .is_some_and(|known| known.before_path() == iri.before_path()) =>
            {
                self.known[..=slot].rotate_right(1);
            }
            _ => {
                self.known.rotate_right(1);
                self.known[0] = Some(iri.to_owned());
            }
        }
        Ok(iri)
    }

    #[cold]
    fn refusal(text: &str) -> SyntaxError {
        if text.starts_with('<') {
            return SyntaxError::TripleTerm;
        }
        match IriRef::parse(text) {
            Ok(_) => SyntaxError::RelativeIri,
            Err(_) => SyntaxError::InvalidIri,
        }
    }
}
