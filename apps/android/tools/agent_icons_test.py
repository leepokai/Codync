"""Self-check for agent_icons.py's path rounding: python3 tools/agent_icons_test.py"""

import importlib.util
import pathlib
import tempfile

spec = importlib.util.spec_from_file_location("agent_icons", pathlib.Path(__file__).with_name("agent_icons.py"))
icons = importlib.util.module_from_spec(spec)
spec.loader.exec_module(icons)

cases = {
    # A decimal that rounds to a whole number keeps the next `.05` a number of its own.
    "M3.392-7.003.05": "M3.39-7 0.05",
    "M1.5.5": "M1.5 0.5",
    # Arc flags are single digits that may touch the next number.
    "a.306.306 0 01.415-.287": "a0.31 0.31 0 0 1 0.41-0.29",
    "A1 1 0 1112 13a1 1 0 0 0 2 3": "A1 1 0 1 1 12 13a1 1 0 0 0 2 3",
    # Exponents, repeated commands and closing paths.
    "L3.3e-05 5zM0 0h24v24H0z": "L0 5zM0 0h24v24H0z",
}
for path, expected in cases.items():
    assert icons.compact(path, 24) == expected, (path, icons.compact(path, 24))
# A square-cornered rect becomes a path; a rounded one isn't converted.
rect = icons.ET.fromstring('<rect xmlns="http://www.w3.org/2000/svg" x="5" y="15" width="10" height="10"/>')
assert icons.path_data(rect) == "M5 15h10v10h-10z", icons.path_data(rect)
rect.set("rx", "2")
assert icons.path_data(rect) is None
assert icons.android_color("currentColor") == "#FF000000"
assert icons.android_color("#37E1BE") == "#FF37E1BE"
assert icons.android_color("#abc") == "#FFAABBCC"
# A logo with fills of its own keeps its colors; black, white and currentColor marks take a tint.
assert icons.keeps_its_colors(icons.ASSETS / "agents" / "doubao.svg")
with tempfile.TemporaryDirectory() as folder:
    def svg(body: str) -> pathlib.Path:
        file = pathlib.Path(folder, "logo.svg")
        file.write_text(f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">{body}</svg>')
        return file

    one_color = svg('<path d="M0 0h1v1z" fill="#000"/><path d="M1 1h1v1z" fill="#FFFFFF"/><path d="M2 2h1v1z" fill="currentColor"/>')
    assert not icons.keeps_its_colors(one_color)
    two_fills = svg('<path d="M0 0h1v1z" fill="#37E1BE"/><path d="M1 1h1v1z" fill="#123456"/>')
    assert icons.keeps_its_colors(two_fills)
    xml = icons.convert(two_fills)
    assert 'android:fillColor="#FF37E1BE"' in xml and 'android:fillColor="#FF123456"' in xml, xml
    clipped = svg(
        '<path d="M0 0h10v10z" fill="#6C4DFF"/>'
        '<g clip-path="url(#tile)"><path d="M-2 -2h20v20z" fill="#FFFFFF"/></g>'
        '<defs><clipPath id="tile"><path d="M0 0h10v10z"/></clipPath></defs>'
    )
    clipped_xml = icons.convert(clipped)
    assert clipped_xml is not None and '<clip-path android:pathData="M0 0h10v10z"/>' in clipped_xml, clipped_xml
    assert clipped_xml.index("#FF6C4DFF") < clipped_xml.index("<clip-path")
    # A plain path after a clipped group stays above that group.
    foreground = svg(
        '<g clip-path="url(#tile)"><path d="M-2 -2h20v20z" fill="#FFFFFF"/></g>'
        '<path d="M2 2h2v2z" fill="#6C4DFF"/>'
        '<defs><clipPath id="tile"><path d="M0 0h10v10z"/></clipPath></defs>'
    )
    foreground_xml = icons.convert(foreground)
    assert foreground_xml is not None
    assert foreground_xml.index("<clip-path") < foreground_xml.index("</group>") < foreground_xml.index("#FF6C4DFF"), foreground_xml
    # A clip path outside <defs> is not painted either.
    bare_clip = svg(
        '<clipPath id="tile"><path d="M0 0h10v10z"/></clipPath>'
        '<g clip-path="url(#tile)"><path d="M-2 -2h20v20z" fill="#FFFFFF"/></g>'
    )
    bare_clip_xml = icons.convert(bare_clip)
    assert bare_clip_xml is not None and bare_clip_xml.count("android:fillColor") == 1, bare_clip_xml
    transformed = svg('<g transform="translate(1 1)"><path d="M0 0h1v1z" fill="#000"/></g>')
    assert icons.convert(transformed) is None
print("agent_icons: ok")
