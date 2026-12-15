"""Run the locked suite against the archive that Cargo packages."""
import json
import subprocess
import tarfile
import tempfile
from pathlib import Path

root = Path(__file__).resolve().parents[1]
workflow = (root / ".github/workflows/ci.yml").read_text()
# Generated release notes must live outside the checkout that Cargo packages.
expected_notes = "${{ runner.temp }}/CHANGELOG_RELEASE.md"
for field in ("output-file", "body_path"):
    if f"{field}: {expected_notes}" not in workflow:
        raise ValueError(f"Release notes {field} must point outside the Cargo package")
metadata = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"],
    cwd=root,
))
package, = metadata["packages"]
stem = f'{package["name"]}-{package["version"]}'

with tempfile.TemporaryDirectory(prefix="rdf-line-package-") as temporary:
    directory = Path(temporary)
    subprocess.run(
        ["cargo", "package", "--locked", "--no-verify", "--target-dir", str(directory)],
        cwd=root, check=True,
    )
    with tarfile.open(directory / "package" / f"{stem}.crate") as archive:
        archive.extractall(directory, filter="data")
    subprocess.run(
        ["cargo", "test", "--locked", "--target-dir", metadata["target_directory"]],
        cwd=directory / stem, check=True,
    )
