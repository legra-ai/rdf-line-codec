# W3C line syntax fixtures

The RDF 1.1 syntax and RDF 1.2 canonical fixtures are from
[W3C RDF Tests at a5296579b3d5](https://github.com/w3c/rdf-tests/tree/a5296579b3d5f1d88d58a63133abe2f8032cb5e1).
The RDF 1.2 syntax manifests and their action fixtures are from
[W3C RDF Tests at 5a757a566e10](https://github.com/w3c/rdf-tests/tree/5a757a566e106f930935714f77ed818a96070d16).
The upstream license and fixture notices are retained.

| Partition | Upstream manifest directory | Cases |
| --- | --- | ---: |
| rdf11-triples | rdf/rdf11/rdf-n-triples | 70 |
| rdf11-quads | rdf/rdf11/rdf-n-quads | 87 |
| rdf12-triples | rdf/rdf12/rdf-n-triples/syntax | 34 |
| rdf12-quads | rdf/rdf12/rdf-n-quads/syntax | 31 |

Each cases.tsv projects the manifest entry list to the declared syntax
expectation and action filename in order. The runner requires every fixture
and checks the count per partition. Negative cases must return a syntax error.
Canonical serialization manifests are separate from these syntax suites.

`rdf12-canonical-literals` contains three input and expected-output pairs
from the pinned RDF 1.2 N-Quads canonical manifest. The writer tests compare
the exact bytes for control characters, directional language tags and UTF-8
boundary characters.

`rdf12-triples-canonical` and `rdf12-quads-canonical` contain the original
manifests and all active action/result pairs at the original upstream revision.
Each `cases.tsv` projects the 41 active entries in manifest order. The
runner checks exact output bytes using the async reader and writer.
