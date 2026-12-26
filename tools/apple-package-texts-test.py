"""Self-check for apple-package-texts.py: python3 tools/apple-package-texts-test.py"""

import os
import pathlib
import plistlib
import re
import subprocess
import sys
import tempfile

TOOL = pathlib.Path(__file__).with_name("apple-package-texts.py")
LANGUAGES = {"en", "de", "es", "fr", "it", "ja", "ko", "pt", "ru", "zh-Hans", "zh-Hant"}
CAMERA = "Scan the pairing code shown on your computer, and take photos to send to your bots."


def build(package, **target):
    """Runs the build phase for a target of these settings, and reads what the package has then."""
    settings = {"TARGET_BUILD_DIR": str(package.parent), "UNLOCALIZED_RESOURCES_FOLDER_PATH": package.name, **target}
    subprocess.run([sys.executable, TOOL], env={**os.environ, **settings}, check=True)
    return {path.stem: {file.stem: plistlib.loads(file.read_bytes()) for file in path.iterdir()} for path in package.iterdir()}


with tempfile.TemporaryDirectory() as folder:
    package = pathlib.Path(folder, "Codync.app")
    iphone = {"PLATFORM_NAME": "iphoneos", "INFOPLIST_KEY_NSCameraUsageDescription": CAMERA, "INFOPLIST_KEY_CFBundleDisplayName": "Codync"}
    texts = build(package, **iphone)
    assert texts.keys() == LANGUAGES, texts.keys()
    english = texts["en"]
    # What iOS asks for is there, under the words of the source: a title, a dialog, a place, and what Siri hears.
    for key in ["Open Live Mode", "Message sent.", "Send ${text} to ${bot}", "Talk to ${applicationName}"]:
        assert english["Localizable"][key] == key, key
    assert english["AppShortcuts"] and all("${applicationName}" in key for key in english["AppShortcuts"])
    assert english["InfoPlist"] == {"NSCameraUsageDescription": CAMERA}
    for language, tables in texts.items():
        for name, table in tables.items():
            assert table.keys() == english[name].keys(), (language, name)
            for key, text in table.items():
                assert set(re.findall(r"\$\{\w+\}", text)) == set(re.findall(r"\$\{\w+\}", key)), (language, text)
        assert language == "en" or tables["InfoPlist"]["NSCameraUsageDescription"] != CAMERA, language

    # A build that changes nothing writes nothing, so the package keeps its signature.
    before = {path: path.stat().st_mtime_ns for path in package.rglob("*.strings")}
    build(package, **iphone)
    assert before == {path: path.stat().st_mtime_ns for path in package.rglob("*.strings")}

    # The Mac's screen helper gets what its badge says, and nothing of the iPhone's.
    badge = build(pathlib.Path(folder, "Codync Screen.app"), PLATFORM_NAME="macosx")
    assert badge.keys() == LANGUAGES, badge.keys()
    assert badge["en"] == {"Localizable": {key: key for key in ["Disconnect", "Your phone is viewing", "{count} viewers"]}}, badge["en"]
    assert "{count}" in badge["zh-Hant"]["Localizable"]["{count} viewers"] and badge["zh-Hant"] != badge["en"]

print("apple package texts: all checks passed")
