use iri_rfc3987::Iri;
use rdf_structural_model::{
    BaseDirection, BlankNodeId, GraphName, LanguageTag, Literal, Quad, Rdf11Literal, Rdf11Quad,
    Rdf11Term, Rdf11Triple, Subject, Term, Triple,
};
use rdf_winnow::{Input, LangDirection, blank_node_label, iri_ref, lang_tag, string_literal_quote};
use tokio::io::AsyncRead;
use winnow::stream::StreamIsPartial;

use crate::{RecordError, RecordReader};

/// Select the RDF grammar accepted by the reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RdfVersion {
    V11,
    V12,
}

/// RDF version labels defined by RDF 1.2 Concepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionAnnouncement {
    V11,
    V12Basic,
    V12,
}

/// A record framing, syntax, or configuration failure.
#[derive(Debug)]
pub enum LineError {
    Record(RecordError),
    Syntax,
    NestingLimit { limit: usize },
    UnsupportedVersion(String),
}

impl std::fmt::Display for LineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Record(error) => error.fmt(f),
            Self::Syntax => f.write_str("invalid RDF line record"),
            Self::UnsupportedVersion(version) => write!(f, "unsupported RDF version {version:?}"),
            Self::NestingLimit { limit } => write!(f, "triple term nesting exceeds {limit}"),
        }
    }
}

impl std::error::Error for LineError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Record(error) => Some(error),
            _ => None,
        }
    }
}

/// Parser configuration for one RDF document. Give independent documents
/// distinct blank-node scopes. A depth of zero disallows triple terms.
pub struct LineSyntax {
    scope: Iri<String>,
    version: RdfVersion,
    depth: usize,
}

impl LineSyntax {
    pub fn new(scope: Iri<String>, version: RdfVersion, depth: usize) -> Self {
        Self {
            scope,
            version,
            depth,
        }
    }

    /// Parse a single physical record without its line terminator.
    pub fn parse_ntriple(&self, record: &[u8]) -> Result<Option<Triple>, LineError> {
        let mut input = record_input(record)?;
        if ignored(&input) || self.version_announcement(&mut input)?.is_some() {
            return Ok(None);
        }
        let triple = self.triple(&mut input, self.depth)?;
        finish(&mut input)?;
        Ok(Some(triple))
    }

    /// Parse a single physical record, retaining its graph name.
    pub fn parse_nquad(&self, record: &[u8]) -> Result<Option<Quad>, LineError> {
        let mut input = record_input(record)?;
        if ignored(&input) || self.version_announcement(&mut input)?.is_some() {
            return Ok(None);
        }
        let triple = self.triple(&mut input, self.depth)?;
        let graph = self.graph(&mut input)?;
        finish(&mut input)?;
        Ok(Some(Quad::new(triple, graph)))
    }

    /// Parse a physical N-Triples record into native RDF 1.1 values.
    /// Requires an RDF 1.1 configuration.
    pub fn parse_rdf11_ntriple(&self, record: &[u8]) -> Result<Option<Rdf11Triple>, LineError> {
        self.parse_rdf11_record(record, |triple, _| Ok(triple))
    }

    /// Parse a physical N-Quads record into native RDF 1.1 values.
    /// Requires an RDF 1.1 configuration.
    pub fn parse_rdf11_nquad(&self, record: &[u8]) -> Result<Option<Rdf11Quad>, LineError> {
        self.parse_rdf11_record(record, |triple, input| {
            Ok(Rdf11Quad::new(triple, self.graph(input)?))
        })
    }

    pub async fn next_rdf11_ntriple<R: AsyncRead + Unpin>(
        &self,
        reader: &mut RecordReader<R>,
    ) -> Result<Option<Rdf11Triple>, LineError> {
        self.require_rdf11()?;
        next_value(reader, |record| self.parse_rdf11_ntriple(record)).await
    }

    pub async fn next_rdf11_nquad<R: AsyncRead + Unpin>(
        &self,
        reader: &mut RecordReader<R>,
    ) -> Result<Option<Rdf11Quad>, LineError> {
        self.require_rdf11()?;
        next_value(reader, |record| self.parse_rdf11_nquad(record)).await
    }

    fn parse_rdf11_record<T>(
        &self,
        record: &[u8],
        statement: impl FnOnce(Rdf11Triple, &mut Input<'_>) -> Result<T, LineError>,
    ) -> Result<Option<T>, LineError> {
        self.require_rdf11()?;
        let mut input = record_input(record)?;
        if ignored(&input) {
            return Ok(None);
        }
        let (subject, predicate) = self.head(&mut input)?;
        let object = match input.first() {
            Some(b'_') => Rdf11Term::BlankNode(self.blank(&mut input)?),
            Some(b'"') => Rdf11Term::Literal(self.literal_parts(&mut input)?.into_rdf11()?),
            _ => Rdf11Term::Iri(iri(&mut input)?),
        };
        space(&mut input);
        let result = statement(Rdf11Triple::new(subject, predicate, object), &mut input)?;
        finish(&mut input)?;
        Ok(Some(result))
    }

    fn require_rdf11(&self) -> Result<(), LineError> {
        if self.version == RdfVersion::V11 {
            Ok(())
        } else {
            Err(LineError::Syntax)
        }
    }

    fn graph(&self, input: &mut Input<'_>) -> Result<GraphName, LineError> {
        match input.first() {
            Some(b'.') => Ok(GraphName::Default),
            Some(b'_') => Ok(GraphName::BlankNode(self.blank(input)?)),
            _ => Ok(GraphName::Iri(iri(input)?)),
        }
    }

    /// Recognize a case-sensitive RDF 1.2 VERSION announcement. This
    /// reports the document hint without changing the configured grammar.
    pub fn parse_version_announcement(
        &self,
        record: &[u8],
    ) -> Result<Option<VersionAnnouncement>, LineError> {
        self.version_announcement(&mut record_input(record)?)
    }

    fn version_announcement(
        &self,
        input: &mut Input<'_>,
    ) -> Result<Option<VersionAnnouncement>, LineError> {
        if !input.starts_with(b"VERSION") {
            return Ok(None);
        }
        if self.version != RdfVersion::V12 {
            return Err(LineError::Syntax);
        }
        take_prefix(input, b"VERSION")?;
        space(input);
        let spelling = string_literal_quote(input).map_err(|_| LineError::Syntax)?;
        space(input);
        if !ignored(input) {
            return Err(LineError::Syntax);
        }
        let spelling = decode(spelling, true)?;
        match spelling.as_str() {
            "1.1" => Ok(Some(VersionAnnouncement::V11)),
            "1.2-basic" => Ok(Some(VersionAnnouncement::V12Basic)),
            "1.2" => Ok(Some(VersionAnnouncement::V12)),
            _ => Err(LineError::UnsupportedVersion(spelling)),
        }
    }

    pub async fn next_ntriple<R: AsyncRead + Unpin>(
        &self,
        reader: &mut RecordReader<R>,
    ) -> Result<Option<Triple>, LineError> {
        next_value(reader, |record| self.parse_ntriple(record)).await
    }

    pub async fn next_nquad<R: AsyncRead + Unpin>(
        &self,
        reader: &mut RecordReader<R>,
    ) -> Result<Option<Quad>, LineError> {
        next_value(reader, |record| self.parse_nquad(record)).await
    }

    fn triple(&self, input: &mut Input<'_>, depth: usize) -> Result<Triple, LineError> {
        // RDF 1.2 triple terms can nest only in object position. Retain the
        // unfinished subject/predicate pairs in a caller-bounded frame stack,
        // rather than consuming a Rust call frame for every nested term.
        let mut parents = Vec::new();
        loop {
            let (subject, predicate) = self.head(input)?;
            if input.starts_with(b"<<(") && self.version == RdfVersion::V12 {
                if parents.len() == depth {
                    return Err(LineError::NestingLimit { limit: self.depth });
                }
                take_prefix(input, b"<<(")?;
                space(input);
                parents.push((subject, predicate));
                continue;
            }
            let object = match input.first() {
                Some(b'_') => Term::BlankNode(self.blank(input)?),
                Some(b'"') => Term::Literal(self.literal_parts(input)?.into_rdf12()?),
                _ => Term::Iri(iri(input)?),
            };
            let mut triple = Triple::new(subject, predicate, object);
            space(input);
            while let Some((subject, predicate)) = parents.pop() {
                take_prefix(input, b")>>")?;
                triple = Triple::new(subject, predicate, Term::triple(triple));
                space(input);
            }
            return Ok(triple);
        }
    }

    fn head(&self, input: &mut Input<'_>) -> Result<(Subject, Iri<String>), LineError> {
        let subject = if input.first() == Some(&b'_') {
            Subject::BlankNode(self.blank(input)?)
        } else {
            Subject::Iri(iri(input)?)
        };
        space(input);
        let predicate = iri(input)?;
        space(input);
        Ok((subject, predicate))
    }

    fn blank(&self, input: &mut Input<'_>) -> Result<BlankNodeId, LineError> {
        let label = blank_node_label(input).map_err(|_| LineError::Syntax)?;
        BlankNodeId::try_new(self.scope.clone(), utf8(label)?.to_owned())
            .map_err(|_| LineError::Syntax)
    }

    fn literal_parts(&self, input: &mut Input<'_>) -> Result<LiteralParts, LineError> {
        let body = string_literal_quote(input).map_err(|_| LineError::Syntax)?;
        let value = decode(body, true)?;
        if self.version == RdfVersion::V12 {
            space(input);
        }
        if input.starts_with(b"^^") {
            take_prefix(input, b"^^")?;
            if self.version == RdfVersion::V12 {
                space(input);
            }
            return Ok(LiteralParts::Typed(value, iri(input)?));
        }
        if input.first() != Some(&b'@') {
            return Ok(LiteralParts::String(value));
        }
        let tag = lang_tag(input).map_err(|_| LineError::Syntax)?;
        let language =
            LanguageTag::try_new(utf8(tag.tag)?.to_owned()).map_err(|_| LineError::Syntax)?;
        let direction = match tag.direction {
            None => return Ok(LiteralParts::Language(value, language)),
            Some(_) if self.version == RdfVersion::V11 => return Err(LineError::Syntax),
            Some(LangDirection::Ltr) => BaseDirection::Ltr,
            Some(LangDirection::Rtl) => BaseDirection::Rtl,
        };
        Ok(LiteralParts::Directional(value, language, direction))
    }
}

enum LiteralParts {
    String(String),
    Typed(String, Iri<String>),
    Language(String, LanguageTag),
    Directional(String, LanguageTag, BaseDirection),
}

impl LiteralParts {
    fn into_rdf11(self) -> Result<Rdf11Literal, LineError> {
        match self {
            Self::String(value) => Ok(Rdf11Literal::string(value)),
            Self::Typed(value, datatype) => {
                Rdf11Literal::typed(value, datatype).map_err(|_| LineError::Syntax)
            }
            Self::Language(value, language) => Ok(Rdf11Literal::language_tagged(value, language)),
            Self::Directional(..) => Err(LineError::Syntax),
        }
    }

    fn into_rdf12(self) -> Result<Literal, LineError> {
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

async fn next_value<R: AsyncRead + Unpin, T>(
    reader: &mut RecordReader<R>,
    parse: impl Fn(&[u8]) -> Result<Option<T>, LineError>,
) -> Result<Option<T>, LineError> {
    while let Some(record) = reader.next_record().await.map_err(LineError::Record)? {
        match parse(record) {
            Ok(None) => continue,
            Ok(value) => return Ok(value),
            Err(error) => {
                reader.stopped = true;
                return Err(error);
            }
        }
    }
    Ok(None)
}

fn utf8(bytes: &[u8]) -> Result<&str, LineError> {
    std::str::from_utf8(bytes).map_err(|_| LineError::Syntax)
}

fn record_input(record: &[u8]) -> Result<Input<'_>, LineError> {
    utf8(record)?;
    if record.contains(&b'\n') || record.contains(&b'\r') {
        return Err(LineError::Syntax);
    }
    let mut input = complete(record);
    space(&mut input);
    Ok(input)
}

fn complete(bytes: &[u8]) -> Input<'_> {
    let mut input = Input::new(bytes);
    let _ = input.complete();
    input
}

fn ignored(input: &Input<'_>) -> bool {
    input.is_empty() || input.first() == Some(&b'#')
}

fn space(input: &mut Input<'_>) {
    let bytes: &[u8] = input;
    let count = bytes
        .iter()
        .take_while(|&&b| matches!(b, b' ' | b'\t'))
        .count();
    *input = complete(&bytes[count..]);
}

fn take_prefix(input: &mut Input<'_>, prefix: &[u8]) -> Result<(), LineError> {
    let bytes: &[u8] = input;
    *input = complete(bytes.strip_prefix(prefix).ok_or(LineError::Syntax)?);
    Ok(())
}

fn finish(input: &mut Input<'_>) -> Result<(), LineError> {
    space(input);
    take_prefix(input, b".")?;
    space(input);
    if ignored(input) {
        Ok(())
    } else {
        Err(LineError::Syntax)
    }
}

fn iri(input: &mut Input<'_>) -> Result<Iri<String>, LineError> {
    let body = iri_ref(input).map_err(|_| LineError::Syntax)?;
    Iri::parse_owned(decode(body, false)?).map_err(|_| LineError::Syntax)
}

fn decode(mut bytes: &[u8], literal: bool) -> Result<String, LineError> {
    let mut output = String::with_capacity(bytes.len());
    while let Some(index) = bytes.iter().position(|&b| b == b'\\') {
        output.push_str(utf8(&bytes[..index])?);
        let escape = *bytes.get(index + 1).ok_or(LineError::Syntax)?;
        bytes = &bytes[index + 2..];
        let width = match escape {
            b'u' => 4,
            b'U' => 8,
            other if literal => {
                output.push(match other {
                    b't' => '\t',
                    b'b' => '\u{8}',
                    b'n' => '\n',
                    b'r' => '\r',
                    b'f' => '\u{c}',
                    b'"' => '"',
                    39 => char::from(39),
                    b'\\' => '\\',
                    _ => return Err(LineError::Syntax),
                });
                continue;
            }
            _ => return Err(LineError::Syntax),
        };
        let digits = bytes.get(..width).ok_or(LineError::Syntax)?;
        if !digits.iter().all(u8::is_ascii_hexdigit) {
            return Err(LineError::Syntax);
        }
        let code = u32::from_str_radix(utf8(digits)?, 16).map_err(|_| LineError::Syntax)?;
        output.push(char::from_u32(code).ok_or(LineError::Syntax)?);
        bytes = &bytes[width..];
    }
    output.push_str(utf8(bytes)?);
    Ok(output)
}
