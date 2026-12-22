"""Self-check that this computer's Xcode runs a package plugin only once we reviewed it: python3 tools/trust-swift-plugins-xcode-test.py

macOS with Xcode only (kit.yml runs it before the iPhone tests; tool-tests.yml, on Linux, skips it). Builds made-up
packages through tools/xcodebuild.sh, all at once, in about 15 seconds."""

import importlib.util
import os
import pathlib
import subprocess
import tempfile
from concurrent.futures import ThreadPoolExecutor

# A git hook runs this with GIT_DIR and friends set: the made-up packages' git must not see them.
for name in [n for n in os.environ if n.startswith("GIT_")]:
    del os.environ[name]

TOOLS = pathlib.Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("trust", TOOLS / "trust-swift-plugins.py")
trust = importlib.util.module_from_spec(spec)
spec.loader.exec_module(trust)

PLAIN = '.target(name: "Dep")'
PLUGIN = """.executableTarget(name: "StampTool"),
        .plugin(name: "StampPlugin", capability: .buildTool(), dependencies: ["StampTool"]),
        .target(name: "Dep", plugins: ["StampPlugin"])"""
MANIFEST = """// swift-tools-version: 6.0
import PackageDescription
let package = Package(name: "%s", products: [.library(name: "%s", targets: ["%s"])], dependencies: [%s], targets: [
        %s])
"""
STAMP_PLUGIN = """import PackagePlugin
@main struct StampPlugin: BuildToolPlugin {
    func createBuildCommands(context: PluginContext, target: Target) throws -> [Command] {
        let stamp = context.pluginWorkDirectoryURL.appending(path: "Stamp.swift")
        return [.buildCommand(displayName: "Stamp", executable: try context.tool(named: "StampTool").url,
                              arguments: [stamp.path()], outputFiles: [stamp])]
    }
}
"""
STAMP_TOOL = """import Foundation
try "let stamp = 1".write(toFile: CommandLine.arguments[1], atomically: true, encoding: .utf8)
"""


def write(folder, files):
    for path, text in files.items():
        (folder / path).parent.mkdir(parents=True, exist_ok=True)
        (folder / path).write_text(text)


def release(folder, version):
    """Commits the package as `version`; its commit."""
    git = ["git", "-C", folder, "-c", "user.name=t", "-c", "user.email=t@invalid", "-c", "core.hooksPath=/dev/null"]
    subprocess.run([*git, "init", "-q"], check=True)
    subprocess.run([*git, "add", "-A"], check=True)
    subprocess.run([*git, "commit", "-qm", version], check=True)
    subprocess.run([*git, "tag", version], check=True)
    return subprocess.run([*git, "rev-parse", "HEAD"], check=True, capture_output=True, text=True).stdout.strip()


def build(scratch, dep, version, reviewed=None):
    """(whether an app using `dep` at `version` builds, the build log, whether the plugin's tool ran).

    `reviewed`: the commit of StampPlugin we reviewed, in a home folder of its own. Without it the build uses this
    account's home, and so any setting there that turns Xcode's check off."""
    app = pathlib.Path(tempfile.mkdtemp(dir=scratch, prefix="app-"))
    write(app, {
        "Package.swift": MANIFEST % ("App", "App", "App", f'.package(url: "{dep.as_uri()}", exact: "{version}")',
                                     f'.target(name: "App", dependencies: [.product(name: "Dep", package: "{dep.name}")])'),
        "Sources/App/App.swift": "import Dep\npublic let app = dep\n",
    })
    env = {**os.environ, "CODYNC_CAS_PATH": str(app / "cas")}
    if reviewed:
        env["CFFIXED_USER_HOME"] = str(app / "home")
        trust.trust([{"packageIdentity": dep.name, "targetName": "StampPlugin", "fingerprint": reviewed}],
                    app / "home/Library/org.swift.swiftpm/security/plugins.json")
    run = subprocess.run([TOOLS / "xcodebuild.sh", "build", "-scheme", "App", "-destination", "generic/platform=macOS",
                          "-derivedDataPath", "build/dd"], cwd=app, env=env, capture_output=True, text=True, check=False)
    return run.returncode == 0, run.stdout + run.stderr, any((app / "build/dd").rglob("Stamp.swift"))


with tempfile.TemporaryDirectory(prefix="swift-plugins-", ignore_cleanup_errors=True) as folder:
    scratch = pathlib.Path(folder).resolve()
    dep = scratch / "codync-made-up"
    write(dep, {"Package.swift": MANIFEST % ("Dep", "Dep", "Dep", "", PLAIN), "Sources/Dep/Dep.swift": "public let dep = 1\n"})
    release(dep, "1.0.0")
    # 1.1.0 adds a plugin; 1.2.0 changes only what its tool does.
    write(dep, {"Package.swift": MANIFEST % ("Dep", "Dep", "Dep", "", PLUGIN), "Plugins/StampPlugin/StampPlugin.swift": STAMP_PLUGIN,
                "Sources/StampTool/main.swift": STAMP_TOOL})
    added = release(dep, "1.1.0")
    write(dep, {"Sources/StampTool/main.swift": STAMP_TOOL + "// Changed.\n"})
    release(dep, "1.2.0")

    cases = {
        "a package with no plugin builds": (("1.0.0",), True, False),
        "a plugin added to a package that had none is refused": (("1.1.0",), False, False),
        "a reviewed plugin builds": (("1.1.0", added), True, True),
        "a reviewed plugin whose source changed is refused": (("1.2.0", added), False, False),
    }
    with ThreadPoolExecutor() as pool:
        runs = {what: pool.submit(build, scratch, dep, *args) for what, (args, _, _) in cases.items()}
    for what, (_, builds, runs_tool) in cases.items():
        built, log, ran = runs[what].result()
        assert (built, ran) == (builds, runs_tool), f"not so: {what} (built {built}, ran the plugin {ran})\n{log[-3000:]}"
        # Refused for the plugin, not for something else that broke.
        assert built or "Validate plug-in" in log, f"{what}, but for another reason:\n{log[-3000:]}"
        print(f"ok: {what}")
