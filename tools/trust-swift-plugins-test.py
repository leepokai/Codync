"""Self-check for trust-swift-plugins.py: python3 tools/trust-swift-plugins-test.py

What Xcode does with the list it writes: tools/trust-swift-plugins-xcode-test.py (macOS)."""

import importlib.util
import json
import pathlib
import tempfile
from concurrent.futures import ThreadPoolExecutor

spec = importlib.util.spec_from_file_location("trust", pathlib.Path(__file__).with_name("trust-swift-plugins.py"))
trust = importlib.util.module_from_spec(spec)
spec.loader.exec_module(trust)


def entry(package, commit, **more):
    return {"fingerprint": commit, "packageIdentity": package, "targetName": "Plugin", **more}


reviewed = [entry("term", "new", version="1.1.0", review="Reads its own checkout.")]

with tempfile.TemporaryDirectory() as folder:
    path = pathlib.Path(folder, "security/plugins.json")

    # No list yet: ours is it, with only the keys Xcode knows.
    trust.trust(reviewed, path)
    assert json.loads(path.read_text()) == [entry("term", "new")]

    # Nothing to add: the file isn't touched.
    before = path.stat()
    trust.trust(reviewed, path)
    assert (path.stat().st_ino, path.stat().st_mtime_ns) == (before.st_ino, before.st_mtime_ns)

    # Ours goes in front of what is trusted already, which all stays: Xcode reads a plugin's first entry only.
    theirs = [entry("lint", "x"), entry("term", "old"), entry("term", "new")]
    path.write_text(json.dumps(theirs))
    trust.trust(reviewed, path)
    assert json.loads(path.read_text()) == [entry("term", "new"), entry("lint", "x"), entry("term", "old")]

    # Builds that start at once lose none of each other's.
    with ThreadPoolExecutor() as pool:
        list(pool.map(lambda n: trust.trust([entry(f"package-{n}", "x")], path), range(20)))
    assert len(json.loads(path.read_text())) == 23

    # A file that isn't Xcode's list is left alone.
    for text in ("{", '{"version": 2}'):
        path.write_text(text)
        try:
            trust.trust(reviewed, path)
            raise AssertionError(f"wrote over {text}")
        except ValueError:
            assert path.read_text() == text
    assert [p.name for p in path.parent.iterdir()] == ["plugins.json"]

print("trust-swift-plugins: ok")
