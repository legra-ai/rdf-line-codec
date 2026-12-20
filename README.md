# rdf-line-codec

Streaming Rust reader and writer for N-Triples and N-Quads.

The first implementation slice provides `RecordReader`, a Tokio pull reader
shared by both formats. It accepts CR, LF, and CRLF, borrows each completed
record, and enforces a caller-supplied byte limit plus 1 KiB of read-ahead.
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

Nesting follows the caller's configured budget, including depths above 32.
The parser uses an explicit frame stack bounded by that budget; the writer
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

The lending reader holds one record and 1 KiB of read-ahead; its peak heap
stays under 0.1 MiB, while sophia's reaches 0.8 MiB.

Time to write 200,000 statements on one core of a hosted runner (Intel Xeon
Platinum 8573C, median of five runs). `cells` has the shape that
[triplify](https://github.com/EKGF/triplify) writes for tables; its N-Quads
encoder is ported into the benchmark. `LineEncoder` and triplify's encoder
fill a buffer per 1,024 statements, and the other writers write to the sink.

| Writer | N-Triples | N-Quads | cells |
| --- | ---: | ---: | ---: |
| `LineEncoder`, borrowed views | 8.5 ms | 10.2 ms | 9.4 ms |
| `LineWriter`, borrowed views | 9.2 ms | 10.7 ms | 8.6 ms |
| `LineWriter`, owned values | 13.6 ms | 14.1 ms | 12.4 ms |
| triplify's encoder | 16.1 ms | 17.6 ms | 10.1 ms |
| sophia | 16.2 ms | 18.0 ms | 12.1 ms |
| rio | 24.4 ms | 28.2 ms | 28.3 ms |
| oxttl | 26.2 ms | 30.1 ms | 30.1 ms |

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
