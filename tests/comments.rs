//! Comments between and beside statements.

use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use memory_budget::reader::MemoryBudget;
use rdf_line_codec::{LineComment, LineError, LineReader, LineSyntax, RdfVersion};

fn reader(source: &str) -> LineReader<&[u8]> {
    let scope = Iri::parse_owned("urn:scope".to_owned()).unwrap();
    let limit = NonZeroUsize::new(1 << 16).unwrap();
    LineReader::new(
        source.as_bytes(),
        limit,
        LineSyntax::new(scope, RdfVersion::V12, 8),
    )
    .with_comments(limit)
}

/// The comments after each statement, and those after the last one.
async fn read(mut reader: LineReader<&[u8]>) -> Vec<Vec<LineComment>> {
    let mut read = Vec::new();
    loop {
        let is_last = reader.next_nquad().await.unwrap().is_none();
        read.push(reader.take_comments());
        if is_last {
            return read;
        }
    }
}

const SOURCE: &str = "# top\n\n  # above \r\n<urn:a> <urn:p> \"# \\u00e9 no comment\" . # one #\n\
     <urn:b#c> <urn:p> _:x <urn:g> .#two\nVERSION \"1.2\" # of it\n<urn:c> <urn:p> 1\u{20}\n";

#[tokio::test]
async fn each_comment_has_its_text_and_its_place() {
    let source = SOURCE.replace(" 1 \n", " <urn:o> .\n#\n \t\n#é");
    for budget in [256, 1 << 16] {
        let reader = reader(&source);
        let reader = reader
            .with_memory_budget(MemoryBudget::new(budget))
            .unwrap();
        let read = read(reader).await;
        let found: Vec<Vec<_>> = read
            .iter()
            .map(|some| {
                let some = some.iter();
                some.map(|it| (it.text(), it.is_beside(), it.is_detached()))
                    .collect()
            })
            .collect();
        assert_eq!(
            found,
            [
                vec![
                    (" top", false, true),
                    (" above ", false, false),
                    (" one #", true, false),
                ],
                vec![("two", true, false)],
                vec![(" of it", false, false)],
                vec![("", false, true), ("é", false, false)],
            ]
        );
        for comment in read.iter().flatten() {
            let at = usize::try_from(comment.position().byte_offset()).unwrap();
            let rest = source[at..].strip_prefix('#').unwrap();
            assert!(rest.starts_with(comment.text()));
            let lines = source[..at].matches('\n').count() + 1;
            assert_eq!(comment.position().line().get(), lines as u64);
        }
    }
}

/// Without taking them the comments stay, in the order of the document.
#[tokio::test]
async fn comments_can_be_taken_later() {
    let source = SOURCE.replace(" 1 \n", " <urn:o> .\n");
    let mut later = reader(&source);
    while later.next_nquad().await.unwrap().is_some() {}
    let each: Vec<_> = read(reader(&source)).await.concat();
    assert_eq!(later.take_comments(), each);
    assert_eq!(later.take_comments(), []);
}

#[tokio::test]
async fn too_many_comments_are_an_error() {
    let source = "# a comment\n".repeat(1000);
    let limit = NonZeroUsize::new(1000).unwrap();
    let mut reader = reader(&source).with_comments(limit);
    let error = reader.next_ntriple().await.unwrap_err();
    assert!(matches!(error, LineError::CommentLimit { limit: 1000 }));
    assert!(reader.error_position().is_some());
}

/// The mark takes no column of the text, but its bytes count.
#[tokio::test]
async fn a_comment_after_a_byte_order_mark() {
    let read = read(reader("\u{FEFF}# top\n")).await.concat();
    assert_eq!(read.len(), 1);
    assert_eq!(read[0].text(), " top");
    assert_eq!(read[0].position().byte_offset(), 3);
}

/// The comments can still be taken after an owned statement.
#[tokio::test]
async fn owned_statements_have_their_comments_too() {
    let lines = [
        "_:x <urn:p> \"a\\tb\"@en--ltr <urn:g> . # one",
        "<urn:a> <urn:p> <<( _:x <urn:q> \"no\" )>> .",
    ];
    let source = lines.join("\n");
    let mut quads = reader(&source);
    let mut triples = reader(lines[1]);
    let other = reader("");
    let syntax = other.syntax();
    for (line, comments) in lines.iter().zip([1, 0]) {
        let quad = quads.next_owned_nquad().await.unwrap();
        assert_eq!(quads.take_comments().len(), comments);
        assert_eq!(quad, syntax.parse_nquad(line.as_bytes()).unwrap());
    }
    assert_eq!(quads.next_owned_nquad().await.unwrap(), None);
    let triple = triples.next_owned_ntriple().await.unwrap();
    assert_eq!(triple, syntax.parse_ntriple(lines[1].as_bytes()).unwrap());
}
