#!/usr/bin/env python3
"""Regenerates the Android agent and cloud provider logos from the desktop app's SVGs.

Each `apps/desktop/src/renderer/assets/agents/<registry>.svg` made only of paths (and square-cornered rects) becomes
`app/src/main/res/drawable/agent_<registry>.xml`. A one-color mark is black and painted at runtime in
the agent's brand (`AgentIcon.kt`), as the iOS template images are. A logo whose paths name colors of
their own (a picture, such as Doubao's) keeps them, and `agentIconIsColor` lists it so it isn't painted. Logos with other shapes fall back to the terminal glyph.
Also writes `AgentIcons.kt`, the `agentIconRes("claude-acp")` lookup. The same for
`assets/providers/<id>.svg`: `provider_<id>.xml` and `ProviderIcons.kt` (`providerIconRes("boat")`;
one this can't convert falls back to the cloud symbol).

Run from apps/android: python3 tools/agent_icons.py (self-check: python3 tools/agent_icons_test.py)
"""
import pathlib
import re
import xml.etree.ElementTree as ET

ROOT = pathlib.Path(__file__).resolve().parent.parent
ASSETS = ROOT.parent / "desktop/src/renderer/assets"
DRAWABLES = ROOT / "app/src/main/res/drawable"
KOTLIN = ROOT / "app/src/main/kotlin/com/codync/android"
SVG = "{http://www.w3.org/2000/svg}"
IGNORED = {"title", "desc", "defs", "clippath"}


def resource(registry: str, prefix: str = "agent_") -> str:
    return prefix + re.sub(r"[^a-z0-9]", "_", registry.lower())


NUMBER = re.compile(r"[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?")


def compact(d: str, size: float) -> str:
    """Rounds path numbers to what a 24dp icon can show (lint flags long paths).

    Reads the path argument by argument: in `1.5.5` the second `.5` is its own number, and in an
    arc (`a.3.3 0 01.4-.2`) the two flags are single digits that may touch the next number.
    """
    places = max(1, 4 - len(str(int(size))))
    out = []
    for command, args in re.findall(r"([MmZzLlHhVvCcSsQqTtAa])([^MmZzLlHhVvCcSsQqTtAa]*)", d):
        values, i = [], 0
        while i < len(args):
            if args[i] in " ,\t\r\n":
                i += 1
            elif command in "aA" and len(values) % 7 in (3, 4):
                values.append(args[i])
                i += 1
            else:
                number = NUMBER.match(args, i)
                if number is None:
                    raise ValueError(f"unreadable path at {command}{args[i:]}")
                values.append(f"{float(number.group()):.{places}f}".rstrip("0").rstrip("."))
                i = number.end()
        out.append(command + "".join(v if n == 0 or v.startswith("-") else " " + v for n, v in enumerate(values)))
    return "".join(out)


def path_data(shape: ET.Element) -> str | None:
    """A path's `d`, or a square-cornered rect as one; None for any other shape."""
    tag = shape.tag.removeprefix(SVG)
    if tag == "path":
        return shape.attrib["d"]
    if tag == "rect" and not {"rx", "ry"} & shape.attrib.keys():
        x, y, w, h = (float(shape.get(name, "0")) for name in ("x", "y", "width", "height"))
        return f"M{x:g} {y:g}h{w:g}v{h:g}h{-w:g}z"
    return None


def android_color(fill: str) -> str:
    """A named fill stays; `currentColor` and anything else become the black a tint replaces."""
    match = re.fullmatch(r"#([0-9A-Fa-f]{3}|[0-9A-Fa-f]{6})", fill)
    if match is None:
        return "#FF000000"
    hexes = match.group(1)
    if len(hexes) == 3:
        hexes = "".join(channel * 2 for channel in hexes)
    return f"#FF{hexes.upper()}"


def keeps_its_colors(svg: pathlib.Path) -> bool:
    """True when a shape's fill is a color other than black or white."""
    root = ET.parse(svg).getroot()
    return any(android_color(e.get("fill", "")) not in {"#FF000000", "#FFFFFFFF"} for e in root.iter() if path_data(e) is not None)


def path_xml(path: ET.Element, root: ET.Element, size: float, indent: str) -> str:
    """One drawn path as an Android vector path."""
    fill = path.get("fill", root.get("fill", "black"))
    stroke = path.get("stroke", root.get("stroke", "none"))
    attrs = [f'android:pathData="{compact(path_data(path), size)}"']
    if fill != "none":
        attrs.append(f'android:fillColor="{android_color(fill)}"')
        if path.get("fill-rule", root.get("fill-rule")) == "evenodd":
            attrs.append('android:fillType="evenOdd"')
        if "fill-opacity" in path.attrib:
            attrs.append(f'android:fillAlpha="{path.attrib["fill-opacity"]}"')
    if stroke != "none":
        attrs.append('android:strokeColor="#FF000000"')
        attrs.append(f'android:strokeWidth="{path.get("stroke-width", root.get("stroke-width", "1"))}"')
        for svg_name, android in (("stroke-linecap", "strokeLineCap"), ("stroke-linejoin", "strokeLineJoin")):
            value = path.get(svg_name, root.get(svg_name))
            if value:
                attrs.append(f'android:{android}="{value}"')
    return f"{indent}<path " + " ".join(attrs) + "/>\n"


def drawn(element: ET.Element, clipped: bool) -> list[tuple[ET.Element, bool]] | None:
    """Paths to paint, and whether a clip on an ancestor group covers them. A clip path itself is not painted."""
    tag = element.tag.removeprefix(SVG)
    if tag == "g" and set(element.attrib) - {"clip-path"}:
        return None
    if tag in {"svg", "g"}:
        nested = clipped or (tag == "g" and "clip-path" in element.attrib)
        items: list[tuple[ET.Element, bool]] = []
        for child in element:
            found = drawn(child, nested)
            if found is None:
                return None
            items.extend(found)
        return items
    if tag in IGNORED:
        return []
    if path_data(element) is None or "transform" in element.attrib:
        return None
    return [(element, clipped)]


def clip_data(root: ET.Element) -> str | None:
    """The one path a logo uses to clip, or None when it doesn't clip."""
    clips = [clip for clip in root.iter(f"{SVG}clipPath")]
    if not clips:
        return None
    if len(clips) != 1:
        return ""
    paths = [path_data(child) for child in clips[0]]
    if len(paths) != 1 or paths[0] is None:
        return ""
    return paths[0]


def paint(shapes: list[tuple[ET.Element, bool]], root: ET.Element, size: float, clip: str | None) -> list[str] | None:
    """Paths in source order. Each clipped run is one clip group, so a later plain path stays on top."""
    if any(is_clipped for _, is_clipped in shapes) and clip is None:
        return None
    lines: list[str] = []
    open_group = False
    for path, is_clipped in shapes:
        if is_clipped and not open_group:
            lines.append("        <group>\n")
            lines.append(f'            <clip-path android:pathData="{compact(clip, size)}"/>\n')
            open_group = True
        elif not is_clipped and open_group:
            lines.append("        </group>\n")
            open_group = False
        lines.append(path_xml(path, root, size, "            " if open_group else "        "))
    if open_group:
        lines.append("        </group>\n")
    return lines


def convert(svg: pathlib.Path, logos: str = "agent logos") -> str | None:
    root = ET.parse(svg).getroot()
    clip = clip_data(root)
    if clip == "":
        return None
    shapes = drawn(root, False)
    if not shapes:
        return None
    x, y, w, h = (float(v) for v in root.attrib["viewBox"].replace(",", " ").split())
    size = max(w, h)
    body = paint(shapes, root, size, clip)
    if body is None:
        return None
    group = f'    <group android:translateX="{0.0 - x:g}" android:translateY="{0.0 - y:g}">\n'
    return (
        '<?xml version="1.0" encoding="utf-8"?>\n'
        f"<!-- {svg.name} from the desktop app's {logos}. Generated by tools/agent_icons.py. -->\n"
        '<vector xmlns:android="http://schemas.android.com/apk/res/android"\n'
        f'    android:width="24dp" android:height="24dp" android:viewportWidth="{w:g}" android:viewportHeight="{h:g}">\n'
        f"{group}{''.join(body)}    </group>\n"
        "</vector>\n"
    )


def raster_logos(prefix: str) -> set[str]:
    """Registry ids that already have a png, for logos a vector drawable can't draw."""
    names = set()
    for png in DRAWABLES.parent.glob(f"drawable-*/{prefix}*.png"):
        names.add(png.stem.removeprefix(prefix).replace("_", "-"))
    return names


def generate(*, folder: str, prefix: str, logos: str, kotlin: str, doc: str, fn: str, param: str, color_fn: str | None = None) -> None:
    source = ASSETS / folder
    for old in DRAWABLES.glob(f"{prefix}*.xml"):
        old.unlink()
    made = []
    colored = []
    for svg in sorted(source.glob("*.svg")):
        xml = convert(svg, logos)
        if xml is None:
            continue
        (DRAWABLES / f"{resource(svg.stem, prefix)}.xml").write_text(xml)
        made.append(svg.stem)
        if keeps_its_colors(svg):
            colored.append(svg.stem)
    # A picture the vector conversion can't draw ships as a png beside the vectors and keeps its colors.
    for name in sorted(raster_logos(prefix) - set(made)):
        made.append(name)
        colored.append(name)
    made.sort()
    colored.sort()
    cases = "\n".join(f'    "{r}" -> R.drawable.{resource(r, prefix)}' for r in made)
    color_cases = "\n".join(f'    "{r}" -> true' for r in colored)
    colors = ""
    if color_fn:
        colors = (
            f"\n/** Logos that carry their own colors. The rest are one-color and tinted. */\n"
            f"internal fun {color_fn}({param}: String?): Boolean = when ({param}) {{\n"
            f"{color_cases}\n"
            "    else -> false\n"
            "}\n"
        )
    (KOTLIN / kotlin).write_text(
        f"// Generated by tools/agent_icons.py: the {logos} converted from the desktop app's SVGs.\n"
        "package com.codync.android\n\n"
        "import androidx.annotation.DrawableRes\n\n"
        f"/** {doc} */\n"
        f"@DrawableRes internal fun {fn}({param}: String?): Int? = when ({param}) {{\n"
        f"{cases}\n"
        "    else -> null\n"
        "}\n"
        f"{colors}"
    )
    print(f"{len(made)} of {len(list(source.glob('*.svg')))} {logos}")


def main() -> None:
    generate(folder="agents", prefix="agent_", logos="agent logos", kotlin="AgentIcons.kt", fn="agentIconRes", param="registry",
             color_fn="agentIconIsColor",
             doc="The logo for an agent's ACP registry id (or Codync's id for agents outside it), or null.")
    generate(folder="providers", prefix="provider_", logos="cloud provider logos", kotlin="ProviderIcons.kt", fn="providerIconRes",
             param="provider", doc="The logo for a cloud provider by the cloud's id for it (`boat`), or null.")


if __name__ == "__main__":
    main()
