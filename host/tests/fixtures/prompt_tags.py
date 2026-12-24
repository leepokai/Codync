"""The tags Codync's host writes in a prompt (docs/architecture/prompt-format.md), as the fake agents read them.

The names come from `host/src/prompt/tag.rs`, the one list of them, so a renamed tag fails here instead of a fake agent
quietly taking the wrong branch. `check` fails a prompt in the old bracket format the same way.
"""

import html
import pathlib
import re

TAG_LIST = pathlib.Path(__file__).resolve().parents[2] / "src" / "prompt" / "tag.rs"
NAMES = frozenset(re.findall(r'^\s*[A-Z]\w* => "([a-z_]+)",$', TAG_LIST.read_text(encoding="utf-8"), re.M))
assert NAMES, f"no tag names in {TAG_LIST}"

# The wrappers prompts had before the tags, at the start of a line: a prompt that still has one is a host this fake
# agent can't read. Quote marks alone (`«bonjour»`) are a message's own words, not a wrapper.
LEGACY = re.compile(
    r"^(?:\[Codync[: ]|\[Task\]|\[Group chat|\[The user's own words|\[Attached files|\[Selected:|\[Your chat passed on)",
    re.M,
)


def check(text):
    """Fails loudly on a prompt in the old bracket format."""
    old = LEGACY.search(text)
    assert not old, f"a prompt in the old format ({old.group(0)!r}): {text[:300]!r}"
    return text


def _known(name):
    assert name in NAMES, f"{name!r} isn't one of Codync's tags ({TAG_LIST})"
    return re.escape(name)


def _pattern(name):
    name = _known(name)
    return re.compile(
        rf'<{name}((?: [a-z_]+="[^"]*")*)>\n(.*?)\n?</{name}(?: nonce="[0-9a-f]+")?>', re.S
    )


def _attrs(raw):
    return {key: html.unescape(value) for key, value in re.findall(r' ([a-z_]+)="([^"]*)"', raw)}


class Tag:
    """One tag of a prompt: its attributes and the text between its lines."""

    def __init__(self, match):
        self.attrs = _attrs(match.group(1))
        self.attrs.pop("nonce", None)
        self.body = match.group(2)
        self.span = match.span()

    def get(self, key, default=None):
        return self.attrs.get(key, default)

    def lines(self):
        """Its own lines: the text between its opening and closing, without the tags inside it."""
        return [line for line in strip_tags(self.body).splitlines() if line]


def find(text, name, **attrs):
    """Every `name` tag in `text` whose attributes include `attrs`, in order."""
    found = [Tag(m) for m in _pattern(name).finditer(text)]
    return [tag for tag in found if all(tag.attrs.get(k) == v for k, v in attrs.items())]


def first(text, name, **attrs):
    """The first `name` tag with `attrs`, or None."""
    found = find(text, name, **attrs)
    return found[0] if found else None


def has(text, name, **attrs):
    return first(text, name, **attrs) is not None


def note(text, kind):
    """The text of the first `<codync_note kind="…">` of `kind`, or None."""
    found = first(text, "codync_note", kind=kind)
    return found.body if found else None


def strip_tags(text, *names):
    """`text` without the `names` tags (every one of Codync's when none are named), what they hold included."""
    for name in names or NAMES:
        text = _pattern(name).sub("", text)
    return re.sub(r"\n{3,}", "\n\n", text).strip("\n")


def came_home(text):
    """What a home's prompt says of its talks and work, whatever the turn is for: its records, then the text without
    them, their note and the list of what is open. A record a side's fork reads names a round, not who it was with."""
    records = [record for record in find(text, "record") if "with" in record.attrs]
    notes = [tag for kind in ("conversations", "event_box") for tag in find(text, "codync_note", kind=kind)]
    for start, end in sorted((tag.span for tag in records + notes), reverse=True):
        text = text[:start] + text[end:]
    return records, re.sub(r"\n{3,}", "\n\n", text).strip("\n")


def relayed(records):
    """What a chat says of `records` that wake it: the words of an outcome that comes as it came, else that it noted
    them."""
    said = [record.body for record in records if record.get("as_it_came")]
    said = [re.sub(r"^[^\n]* replied to your send_message request [^\n]*:\n+", "", body, flags=re.M) for body in said]
    said = ["failed" if "couldn't finish your send_message request" in body else body for body in said]
    return "Relayed: " + " | ".join(said) if said else "Noted"


def unwrap(text, *names):
    """`text` with each `names` tag (a `<user_message>` and an `<outside_app>` when none are named) replaced by the tags
    inside it (the message it replies to, a picked skill, its files), then a paragraph of what it says, so a message's
    last paragraph is its words."""
    def opened(match):
        body = match.group(2)
        inside = sorted((m.span(), m.group(0)) for name in NAMES for m in _pattern(name).finditer(body))
        return "\n\n".join([tag for _, tag in inside] + [strip_tags(body)])

    for name in names or ("user_message", "outside_app"):
        text = _pattern(name).sub(opened, text)
    return text
