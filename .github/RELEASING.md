# Release policy

Use Cargo as the version authority and the Legra shared tested-main release
workflow in [CI](workflows/ci.yml). The test job builds the Cargo archive and
runs the locked suite from its extracted contents, including the W3C fixtures.

The shared workflow plans patch releases during alpha. Minor and major
releases require explicit owner approval of the version and release scope.
The release writer prepares a revision, CI tests that revision, and the
publisher tags and publishes the tested package.
