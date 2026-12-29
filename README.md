# rdf-line-codec

Streaming Rust reader and writer for N-Triples and N-Quads.

The first implementation slice provides `RecordReader`, a Tokio pull reader
shared by both formats. It accepts CR, LF, and CRLF, borrows each completed
record, and enforces a caller-supplied byte limit plus a [memory budget](#memory), by default 1 KiB,
of read-ahead.
Dropping a pending read preserves the partial record. `LineSyntax` parses individual records
or pulls the next triple or quad asynchronously. It returns
`rdf-structural-model` values and takes a document blank-node scope, a grammar
version, and a triple-term nesting limit. N-Quads preserves blank-node graph
names. A stream error terminates that reader.

`LineReader` is the fast path. It pairs a `RecordReader` with a
`LineSyntax` and lends each triple or quad as borrowed `&str` model values
(`next_ntriple`, `next_nquad`, `next_rdf11_ntriple`, `next_rdf11_nquad`),
valid until the next pull. Each record is checked for UTF-8 once and
unescaped in place, IRIs and strings are delimited by `memchr` and then
validated, and an IRI that shares the scheme and authority of a recent one
is validated from its path on. Nothing is allocated per statement. The
`parse_*_in_place` methods lend from a caller's mutable record the same way;
the owned `parse_*` and `LineSyntax::next_*` methods copy the lent value.

RDF counts `"a"` and `"a"^^xsd:string` as one term. For applications that keep
them apart, `LineReader::lend_ntriple` and `lend_nquad` return the statement with
a `DatatypeOrigin`: `Written`, `Implied`, or `None` without a literal.
`LineReader::datatype_origin` and `RecordReader::datatype_origin` answer the same
for the statement returned last. One answer is enough, because a statement has at
most one literal: its object, or the object of its innermost triple term. The
writers leave `xsd:string` out unless the statement says otherwise:
`QuadView::from(&quad).with_datatype_origin(origin)`.

`LineReader::error_position` is the byte offset and line at which the record
that failed starts, and `RecordReader::record_position` the same for any record
lent. A lone CR ends a record but does not count as a line. Neither depends on
how the input was divided into reads.

`LineWriter::preserving_blank_node_labels` writes the labels of one scope as they
are. The caller vouches that each names one node, and the writer refuses a node
of another scope and a label that the line formats cannot write.
`LineWriter::new` encodes scope and label instead.

Nesting follows the caller's configured budget, up to 128 levels. More count as
128, because copying, comparing or dropping a triple term takes stack for every
level. The parser uses an explicit frame stack bounded by that budget; the writer
walks nested object terms without recursive calls. A value beyond the budget
fails before delivery. This text-codec budget is independent of the structural
model's Serde decoding limits. Callers also bound physical records and encoded
output records, and choose depths appropriate to downstream term processing.

`LineSyntax::new` and `LineWriter::new` return their configured values directly.
Parsing, staging and I/O remain fallible. Callers migrating from 0.0.1 remove
the constructor `?` or `unwrap()`; the obsolete `InvalidNestingLimit` errors
are removed.

`LineWriter` stages one bounded record at a time and writes it through
Tokio. `stage_*` encodes a record in memory, `write_staged` hands it to the
sink, and `flush` also flushes the sink. Await `write_staged` after each
record and `flush` at the end: flushing every record defeats a `BufWriter`
and ruins compression. `write_staged` returns when the sink has accepted the
whole record and waits while it accepts none. Either step can be resumed on
the same writer after a cancellation. The writer makes one sink write per
record, so buffer a sink whose writes are expensive.

Both writers take borrowed statements. `stage_nquad` and `stage_ntriple`
accept a `QuadView` or `TripleView` of the caller's own text, a reference to
an owned structural value, or one lent by `LineReader`; all take the same
path and none is copied before it is encoded. An `IriView` is proof of
validation: it comes free from an `iri_rfc3987::Iri`, or from
`IriView::parse`, which validates text once and can be kept.
`IriView::new_unchecked` is for text that another component has validated.

`LineSyntax::parse_term` and `LineEncoder::encode_term` read and write one term on
its own: an IRI, blank node, literal or triple term in N-Triples syntax, as an
argument, a table cell or a message holds it. `parse_term_in_place` lends the term
from the caller's text. Both follow the same version, nesting and byte limits as
statements.

`LineEncoder` is the writer without a sink. It appends lines to a caller's
`Vec<u8>`, for example to encode batches on several threads; a refused
statement leaves the buffer as it was.

Blank-node labels
are generated from scoped identities without a dataset-sized map. The reader
recognizes RDF 1.2 version announcements as document hints. RDF 1.2 writers
can stage an explicit announcement using `stage_version_announcement`.
The announcement follows the same byte limit and resumable flush contract
as triples and quads. The hint leaves the configured grammar unchanged.

With `RdfVersion::V11`, call `parse_rdf11_ntriple` or `parse_rdf11_nquad`
for individual records, or `next_rdf11_ntriple` or `next_rdf11_nquad` for
Tokio streams. These methods return native RDF 1.1 values and preserve
ordinary datatype IRIs such as `rdf:dirLangString`, whose literal rules
changed in RDF 1.2. Stage native triples and quads with
`stage_rdf11_ntriple` or `stage_rdf11_nquad`, then await `write_staged` before
staging another record. Native RDF 1.1 values follow RDF 1.1 Concepts term
equality: a simple literal equals its `xsd:string` form, language tags compare
case-insensitively, IRIs and lexical forms compare without normalization after
escape decoding, and blank-node labels are scoped to the reader's document.
The original reader and writer methods accept
RDF 1.2 structural values in both grammar modes.

The [pinned W3C syntax suites](tests/fixtures/w3c/README.md) cover 222 N-Triples
and N-Quads cases across RDF 1.1 and RDF 1.2. The writer also round-trips all
109 positive documents under a per-document blank-node renaming. The
native RDF 1.1 reader and writer also round-trip all 94 positive RDF 1.1
documents with source blank-node labels preserved. All 82 entries in the pinned RDF 1.2 canonical N-Triples and N-Quads
manifests match their expected output byte for byte. These tests include
whitespace around literal suffixes and an explicit single-scope writer mode
that preserves valid source blank-node labels. RDF 1.1 N-Triples writes literal tabs directly under the canonical
literal rules. The default writer can encode identities from multiple scopes. Neither label policy performs dataset
canonicalization.

## As a format for any program

A loader or a validator that takes any `OntologyFormat` of `owl-structural-model`
needs no codec of its own. With the feature `format`, `NTriplesFormat` gives the
triples of N-Triples documents, and `RdfFormat` of `owl-rdf-mapping` makes an
ontology of them:

```toml
rdf-line-codec = { version = "0.0", features = ["format"] }
```

This crate depends on no mapping to OWL. An error has its line, and the error of
this crate as its cause; a line that is too long is an error of the kind `Limit`.

## Performance

`cargo bench --bench comparison` reads and writes a generated 200,000-statement
corpus with this crate and with oxttl, rio and sophia; the scheduled
competitor-watch workflow runs it on a hosted runner. Instructions retired
per read of the corpus (macOS, `BENCH_SUBJECT`, net of setup):

| Reader | N-Triples | N-Quads |
| --- | ---: | ---: |
| `LineReader`, RDF 1.2 values | 716 M | 827 M |
| `LineReader`, RDF 1.1 values | 607 M | 689 M |
| owned `LineSyntax::next_*` | 1,261 M | 1,500 M |
| sophia | 946 M | 1,057 M |
| oxttl | 1,766 M | 1,983 M |
| rio | 2,491 M | 2,810 M |

The lending reader holds one record and, by default, 1 KiB of read-ahead; its peak heap
stays under 0.1 MiB, while sophia's reaches 0.8 MiB.

Time to write 200,000 statements on one core of a hosted runner (AMD EPYC
9V45, median of seven runs). `cells` has the shape that
[triplify](https://github.com/EKGF/triplify) writes for tables; its N-Quads
encoder is ported into the benchmark. `LineEncoder` and triplify's encoder
fill a buffer per 1,024 statements, and the other writers write to the sink.

| Writer | N-Triples | N-Quads | cells |
| --- | ---: | ---: | ---: |
| `LineEncoder`, borrowed views | 4.4 ms | 5.3 ms | 4.0 ms |
| `LineWriter`, borrowed views | 4.9 ms | 5.8 ms | 4.4 ms |
| `LineWriter`, owned values | 7.6 ms | 8.3 ms | 4.5 ms |
| triplify's encoder | 6.7 ms | 7.2 ms | 4.3 ms |
| sophia | 15.2 ms | 16.1 ms | 15.7 ms |
| rio | 22.8 ms | 25.4 ms | 23.8 ms |
| oxttl | 24.1 ms | 25.9 ms | 23.9 ms |

## Memory

`with_memory_budget` on `RecordReader` and `LineReader` sets how many bytes the
read-ahead buffer may take. The budget changes speed and memory, never which
records are read or when one is returned: a record is returned as soon as its
bytes have arrived, whatever the size of the buffer. A record that spans two
reads is assembled in a buffer of its own, which grows by a quarter or more
when it is full, and never beyond the record limit.

```rust
use std::num::NonZeroUsize;

use rdf_line_codec::{LineReader, LineSyntax, MemoryBudget, MemoryBudgetError};
use tokio::fs::File;

fn roomy(
    file: File,
    limit: NonZeroUsize,
    syntax: LineSyntax,
) -> Result<LineReader<File>, MemoryBudgetError> {
    LineReader::new(file, limit, syntax).with_memory_budget(MemoryBudget::new(64 * 1024))
}
```

`MemoryBudget`, `MemoryBudgetError` and `LengthHint` come from
[`memory-budget`](https://docs.rs/memory-budget/latest/memory_budget/reader/),
which the other codecs share. The default is 1 KiB and the smallest budget,
`MINIMUM_MEMORY_BUDGET`, 256 bytes; less is refused. A buffer larger than 1 KiB
starts at 1 KiB and doubles only while reads fill it, so a slow source never
pays for a large budget.

Time relative to the default, and peak heap, for a 25 MB document (median
of five hosted runners):

| Budget | Time, in memory | Time, `tokio::fs` | Peak heap, in memory | Peak heap, `tokio::fs` |
| ---: | ---: | ---: | ---: | ---: |
| 256 B | 1.01 | 2.34 | 0.6 KB | 1.3 KB |
| 512 B | 1.01 | 1.24 | 0.8 KB | 1.8 KB |
| 1 KiB (default) | 1.00 | 1.00 | 1.4 KB | 2.8 KB |
| 4 KiB | 0.99 | 0.39 | 6.3 KB | 10.7 KB |
| 16 KiB | 0.99 | 0.27 | 24.8 KB | 41.4 KB |
| 64 KiB | 0.99 | 0.24 | 98.5 KB | 164.3 KB |
| 256 KiB | 0.99 | 0.23 | 393.4 KB | 655.8 KB |

In memory a larger buffer gains nothing. Every read of a `tokio::fs::File` is a
round trip to another thread, and there 16 to 64 KiB gives nearly all of the
gain. The peak for a file includes tokio's own buffer, as large as this one.

### Many files

`into_buffers` drops the source and all state of its document and returns its
`ReaderBuffers`; `with_buffers` reads another document in them. Nothing carries
over, also when the earlier document failed or was abandoned.
`with_length_hint` passes a file's expected length: a small file then gets a
buffer of its own size and a large one the full budget at once. A wrong hint
changes no result.

`cargo bench --bench many_files` reads tiny files of up to 8 KB (time relative
to a new default reader per file, median of five hosted runners):

| | Time, in memory | Time, `tokio::fs` | Peak heap, `tokio::fs` |
| --- | ---: | ---: | ---: |
| New reader per file | 1.00 | 1.00 | 2.6 KB |
| Reused buffers | 0.99 | 0.95 | 2.8 KB |
| Reused, 64 KiB budget | | 0.59 | 21.0 KB |
| Reused, 64 KiB budget, length hint | | 0.59 | 13.0 KB |
| The same, files through one `tokio::fs::read` | | 0.39 | 18.8 KB |

Reuse mainly halves the allocations. The budget brings the time gain, and
reading a file that is known to be small at once brings more. The hint saves
memory rather than time.

## Standards and conformance targets

Read and write [N-Triples 1.1](https://www.w3.org/TR/n-triples/), [N-Quads 1.1](https://www.w3.org/TR/n-quads/), [N-Triples 1.2](https://www.w3.org/TR/rdf12-n-triples/) and [N-Quads 1.2](https://www.w3.org/TR/rdf12-n-quads/).

The shared RDF stack targets full [RDF 1.1](https://www.w3.org/TR/rdf11-concepts/) and
[RDF 1.2](https://www.w3.org/TR/rdf12-concepts/) support. Each RDF codec will
track applicable syntax, processing and round-trip evidence separately by
revision. Use pinned specification snapshots and official test suites, and
record draft revisions and unsupported cases explicitly. OWL codecs and
validators follow their OWL 2 specifications. The mapper owns conversion
between OWL structural values and RDF graphs.

These are implementation targets. Conformance will be reported with test evidence.

## Related projects

- [rdf-turtle-codec](https://github.com/legra-ai/rdf-turtle-codec)
- [rdf-xml-codec](https://github.com/legra-ai/rdf-xml-codec)
- [rdf-jsonld-codec](https://github.com/legra-ai/rdf-jsonld-codec)
- [rdf-rdfa-codec](https://github.com/legra-ai/rdf-rdfa-codec)
- [owl-functional-codec](https://github.com/legra-ai/owl-functional-codec)
- [owl-xml-codec](https://github.com/legra-ai/owl-xml-codec)
- [owl-manchester-codec](https://github.com/legra-ai/owl-manchester-codec)
- [owl-rdf-mapping](https://github.com/legra-ai/owl-rdf-mapping)
- [owl-profile-validator](https://github.com/legra-ai/owl-profile-validator)

See the [OWL ecosystem map](https://github.com/legra-ai/owl-structural-model/blob/main/ECOSYSTEM.md).
