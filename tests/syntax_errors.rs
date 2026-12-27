//! Each refused record says what was wrong with it.

use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use rdf_line_codec::{LineEncoder, LineError, LineSyntax, RdfVersion, SyntaxError};
use rdf_structural_model::Term;

fn syntax(version: RdfVersion) -> LineSyntax {
    LineSyntax::new(
        Iri::parse_owned("urn:scope".to_owned()).unwrap(),
        version,
        usize::MAX,
    )
}

fn reason(version: RdfVersion, record: &[u8]) -> SyntaxError {
    match syntax(version).parse_nquad(record) {
        Err(LineError::Syntax(reason)) => reason,
        other => panic!("{}: {other:?}", String::from_utf8_lossy(record)),
    }
}

#[test]
fn a_record_says_why_it_was_refused() {
    use SyntaxError as Why;
    for (record, expected) in [
        ("<urn:s> <urn:p>\n<urn:o> .", Why::LineEnding),
        ("urn:s <urn:p> <urn:o> .", Why::Subject),
        (r#""s" <urn:p> <urn:o> ."#, Why::Subject),
        ("<urn:s> _:p <urn:o> .", Why::Predicate),
        ("<urn:s> a <urn:o> .", Why::Predicate),
        ("<urn:s> <urn:p> .", Why::Object),
        ("<urn:s> <urn:p> 1 .", Why::Object),
        ("<urn:s> <urn:p> 'o' .", Why::Object),
        ("<urn:s> <urn:p> <urn:o>", Why::GraphOrTerminator),
        (r#"<urn:s> <urn:p> <urn:o> "g" ."#, Why::GraphOrTerminator),
        ("<urn:s> <urn:p> <urn:o> <urn:g>", Why::MissingTerminator),
        ("<urn:s> <urn:p> <urn:o> . <urn:s>", Why::TrailingText),
        (
            r#"<urn:s> <urn:p> "1"^^xsd:integer ."#,
            Why::MissingDatatype,
        ),
        (r#"<urn:s> <urn:p> "1"^^<integer> ."#, Why::RelativeIri),
        ("<urn:s> <p> <urn:o> .", Why::RelativeIri),
        ("<urn:s> <urn:p> <urn:a b> .", Why::InvalidIri),
        ("<urn:s> <urn:p> <http://[> .", Why::InvalidIri),
        ("<urn:s> <urn:p> <urn:o .", Why::UnterminatedIri),
        ("<urn:s> <urn:p> _:- .", Why::BlankNodeLabel),
        (r#"<urn:s> <urn:p> "o ."#, Why::UnterminatedString),
        (r#"<urn:s> <urn:p> "\x" ."#, Why::Escape),
        (r#"<urn:s> <urn:p> "\uD800" ."#, Why::Escape),
        (r#"<urn:s> <urn:p> "o"@- ."#, Why::LanguageTag),
        (
            r#"<urn:s> <urn:p> "o"^^<http://www.w3.org/1999/02/22-rdf-syntax-ns#langString> ."#,
            Why::LanguageDatatype,
        ),
        (
            "<<( <urn:a> <urn:b> <urn:c> )>> <urn:p> <urn:o> .",
            Why::TripleTerm,
        ),
        (
            "<urn:s> <urn:p> <<( <urn:a> <urn:b> <urn:c> .",
            Why::UnterminatedTripleTerm,
        ),
        ("VERSION 1.2", Why::VersionAnnouncement),
        (r#"VERSION "1.2" ."#, Why::VersionAnnouncement),
    ] {
        assert_eq!(
            reason(RdfVersion::V12, record.as_bytes()),
            expected,
            "{record}"
        );
    }
    assert_eq!(reason(RdfVersion::V12, b"<urn:\xff>"), Why::Encoding);
    for (record, expected) in [
        (r#"<urn:s> <urn:p> "o"@en--ltr ."#, Why::BaseDirection),
        (
            "<urn:s> <urn:p> <<( <urn:a> <urn:b> <urn:c> )>> .",
            Why::TripleTerm,
        ),
        (r#"VERSION "1.1""#, Why::VersionAnnouncement),
    ] {
        assert_eq!(
            reason(RdfVersion::V11, record.as_bytes()),
            expected,
            "{record}"
        );
    }
    assert!(matches!(
        syntax(RdfVersion::V12).parse_rdf11_ntriple(b"<urn:s> <urn:p> <urn:o> ."),
        Err(LineError::Syntax(Why::RequiresRdf11))
    ));
    assert_eq!(
        LineError::from(Why::RelativeIri).to_string(),
        "invalid RDF line record: the IRI is relative"
    );
}

/// `levels` triple terms inside one another.
fn nested(levels: usize) -> String {
    format!(
        "<urn:s> <urn:p> {}<urn:o>{} .",
        "<<( <urn:s> <urn:p> ".repeat(levels),
        " )>>".repeat(levels)
    )
}

#[test]
fn the_deepest_triple_terms_fit_a_small_stack() {
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(|| {
            let syntax = syntax(RdfVersion::V12);
            let text = nested(128);
            let quad = syntax.parse_nquad(text.as_bytes()).unwrap().unwrap();
            assert_eq!(quad.clone(), quad);
            let limit = NonZeroUsize::new(1 << 16).unwrap();
            let encoder = LineEncoder::new(RdfVersion::V12, limit, usize::MAX);
            let mut written = Vec::new();
            encoder.encode_nquad(&quad, &mut written).unwrap();
            assert_eq!(String::from_utf8(written).unwrap().trim_end(), text);
            assert!(matches!(
                syntax.parse_nquad(nested(129).as_bytes()),
                Err(LineError::NestingLimit { limit: 128 })
            ));
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Every method that takes a record checks for itself that it is one line,
/// inside a string too.
#[test]
fn no_method_accepts_a_line_ending_in_a_record() {
    fn refused<T>(result: Result<T, LineError>) -> bool {
        matches!(result, Err(LineError::Syntax(SyntaxError::LineEnding)))
    }
    let (rdf11, rdf12) = (syntax(RdfVersion::V11), syntax(RdfVersion::V12));
    for ending in ["\n", "\r", "\r\n"] {
        let text = format!("<urn:s> <urn:p> \"a{ending}b\" .");
        let record = text.as_bytes();
        assert!(refused(rdf12.parse_ntriple(record)));
        assert!(refused(rdf12.parse_nquad(record)));
        assert!(refused(rdf11.parse_rdf11_ntriple(record)));
        assert!(refused(rdf11.parse_rdf11_nquad(record)));
        let term = format!("\"a\\t{ending}b\"");
        assert!(refused(rdf12.parse_term(term.as_bytes())));
        let version = format!("VERSION \"1.2{ending}\"");
        assert!(refused(
            rdf12.parse_version_announcement(version.as_bytes())
        ));
    }
}

#[test]
fn a_string_ends_at_the_first_quote_that_no_backslash_escapes() {
    let syntax = syntax(RdfVersion::V12);
    for (text, expected) in [
        (r#""""#, Some("")),
        (r#""\"""#, Some("\"")),
        (r#""a\\""#, Some("a\\")),
        (r#""é\"é""#, Some("é\"é")),
        (r#"""#, None),
        (r#""a"#, None),
        (r#""a\"#, None),
        (r#""a\""#, None),
    ] {
        match (syntax.parse_term(text.as_bytes()), expected) {
            (Ok(Term::Literal(literal)), Some(expected)) => {
                assert_eq!(literal.lexical(), expected);
            }
            (Err(LineError::Syntax(SyntaxError::UnterminatedString)), None) => {}
            (other, _) => panic!("{text}: {other:?}"),
        }
    }
}
