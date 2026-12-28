//! This terminal's interface language. The phrase table is the one the phone apps ship.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::LazyLock;
#[cfg(not(test))]
use std::sync::Mutex;

use chrono::Locale;

#[cfg(not(test))]
use crate::LockExt;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ChineseScript {
    Hans,
    Hant,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum AppLanguage {
    System,
    Zh,
    ZhHant,
    En,
    Ja,
    Ko,
    Fr,
    De,
    Es,
    PtBr,
    Ru,
    It,
}

impl AppLanguage {
    fn parse(raw: &str) -> Self {
        match raw {
            "zh" | "zh-Hans" => Self::Zh,
            "zh-Hant" => Self::ZhHant,
            "en" => Self::En,
            "ja" => Self::Ja,
            "ko" => Self::Ko,
            "fr" => Self::Fr,
            "de" => Self::De,
            "es" => Self::Es,
            "pt-BR" => Self::PtBr,
            "ru" => Self::Ru,
            "it" => Self::It,
            _ => Self::System,
        }
    }

    fn stored(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Zh => "zh",
            Self::ZhHant => "zh-Hant",
            Self::En => "en",
            Self::Ja => "ja",
            Self::Ko => "ko",
            Self::Fr => "fr",
            Self::De => "de",
            Self::Es => "es",
            Self::PtBr => "pt-BR",
            Self::Ru => "ru",
            Self::It => "it",
        }
    }

    fn next(self) -> Self {
        match self {
            Self::System => Self::Zh,
            Self::Zh => Self::ZhHant,
            Self::ZhHant => Self::En,
            Self::En => Self::Ja,
            Self::Ja => Self::Ko,
            Self::Ko => Self::Fr,
            Self::Fr => Self::De,
            Self::De => Self::Es,
            Self::Es => Self::PtBr,
            Self::PtBr => Self::Ru,
            Self::Ru => Self::It,
            Self::It => Self::System,
        }
    }
}

static HANS: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../apps/ios/Kit/Sources/CodyncKit/Resources/Languages/zh-Hans.json"))
        .expect("zh-Hans.json is a string map")
});

static HANT: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../apps/ios/Kit/Sources/CodyncKit/Resources/Languages/zh-Hant.json"))
        .expect("zh-Hant.json is a string map")
});

static JA: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../apps/ios/Kit/Sources/CodyncKit/Resources/Languages/ja.json"))
        .expect("ja.json is a string map")
});

static KO: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../apps/ios/Kit/Sources/CodyncKit/Resources/Languages/ko.json"))
        .expect("ko.json is a string map")
});

static FR: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../apps/ios/Kit/Sources/CodyncKit/Resources/Languages/fr.json"))
        .expect("fr.json is a string map")
});

static DE: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../apps/ios/Kit/Sources/CodyncKit/Resources/Languages/de.json"))
        .expect("de.json is a string map")
});

static ES: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../apps/ios/Kit/Sources/CodyncKit/Resources/Languages/es.json"))
        .expect("es.json is a string map")
});

static PT_BR: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../apps/ios/Kit/Sources/CodyncKit/Resources/Languages/pt-BR.json"))
        .expect("pt-BR.json is a string map")
});

static RU: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../apps/ios/Kit/Sources/CodyncKit/Resources/Languages/ru.json"))
        .expect("ru.json is a string map")
});

static IT: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../apps/ios/Kit/Sources/CodyncKit/Resources/Languages/it.json"))
        .expect("it.json is a string map")
});

/// The saved choice, read once. Tests never touch it: they each set their own language (`TEST_LANGUAGE`).
#[cfg(not(test))]
static PREFERENCE: LazyLock<Mutex<AppLanguage>> = LazyLock::new(|| Mutex::new(read_preference()));

#[cfg(not(test))]
const FILE: &str = "tui-language";

#[cfg(not(test))]
fn read_preference() -> AppLanguage {
    super::choice::read(FILE).map_or(AppLanguage::System, |text| AppLanguage::parse(text.trim()))
}

#[cfg(test)]
thread_local! {
    /// A test's language: its own thread's, so tests running in parallel never switch it under each other, and never
    /// the developer's saved choice. English unless the test sets another (`set_language`).
    static TEST_LANGUAGE: std::cell::Cell<AppLanguage> = const { std::cell::Cell::new(AppLanguage::En) };
}

/// The language chosen: the saved choice.
#[cfg(not(test))]
fn preference() -> AppLanguage {
    // Copied out, the lock released at once: a second lock of `PREFERENCE` while one is held
    // freezes the terminal, and the palette asks for the language on every row.
    *PREFERENCE.locked()
}

/// In a test, that test's own language (`set_language`).
#[cfg(test)]
fn preference() -> AppLanguage {
    TEST_LANGUAGE.get()
}

/// Chooses `next` and keeps it for the next run; returns the choice it replaces.
#[cfg(not(test))]
fn set_preference(next: AppLanguage) -> AppLanguage {
    let previous = std::mem::replace(&mut *PREFERENCE.locked(), next);
    if let Err(error) = super::choice::write(FILE, next.stored()) {
        tracing::warn!(error = format!("{error:#}"), "couldn't save the terminal language");
    }
    previous
}

/// In a test, sets that test's own language only, and saves nothing.
#[cfg(test)]
fn set_preference(next: AppLanguage) -> AppLanguage {
    TEST_LANGUAGE.replace(next)
}

fn system_locale() -> Option<String> {
    std::env::var("LC_ALL").or_else(|_| std::env::var("LC_MESSAGES")).or_else(|_| std::env::var("LANG")).ok()
}

/// `zh-Hant`, `zh_TW`, `zh_HK` and `zh_MO` read Traditional. Other Chinese locales read Simplified.
fn system_script_of(value: &str) -> Option<ChineseScript> {
    let id = value.to_ascii_lowercase().split('.').next().unwrap_or("").replace('_', "-");
    if !id.starts_with("zh") {
        return None;
    }
    if id.contains("hant") || id.contains("-tw") || id.contains("-hk") || id.contains("-mo") {
        Some(ChineseScript::Hant)
    } else {
        Some(ChineseScript::Hans)
    }
}

/// The table for the saved choice. Traditional falls back to Simplified for a missing line.
fn resolved_language(preference: AppLanguage, locale: &str) -> AppLanguage {
    if preference != AppLanguage::System {
        return preference;
    }
    match system_script_of(locale) {
        Some(ChineseScript::Hans) => AppLanguage::Zh,
        Some(ChineseScript::Hant) => AppLanguage::ZhHant,
        None => {
            let locale = locale.to_ascii_lowercase();
            let language = locale.split(['-', '_', '.']).next().unwrap_or("en");
            match language {
                "pt" => AppLanguage::PtBr,
                _ => match AppLanguage::parse(language) {
                    AppLanguage::System => AppLanguage::En,
                    language => language,
                },
            }
        }
    }
}

fn language() -> AppLanguage {
    resolved_language(preference(), &system_locale().unwrap_or_default())
}

/// How the terminal's language writes a day of the year and one of the week, for chrono: "Oct 20" and "Tue", "10月20日"
/// and "週二".
pub(in crate::tui) fn day_formats() -> (Locale, &'static str, &'static str) {
    match language() {
        AppLanguage::En | AppLanguage::System => (Locale::en_US, "%b %-d", "%a"),
        AppLanguage::Zh => (Locale::zh_CN, "%-m月%-d日", "周%a"),
        AppLanguage::ZhHant => (Locale::zh_TW, "%-m月%-d日", "週%a"),
        AppLanguage::Ja => (Locale::ja_JP, "%-m月%-d日", "%a"),
        AppLanguage::Ko => (Locale::ko_KR, "%-m월 %-d일", "%a"),
        AppLanguage::De => (Locale::de_DE, "%-d. %b", "%a"),
        AppLanguage::Fr => (Locale::fr_FR, "%-d %b", "%a"),
        AppLanguage::Es => (Locale::es_ES, "%-d %b", "%a"),
        AppLanguage::PtBr => (Locale::pt_BR, "%-d %b", "%a"),
        AppLanguage::Ru => (Locale::ru_RU, "%-d %b", "%a"),
        AppLanguage::It => (Locale::it_IT, "%-d %b", "%a"),
    }
}

fn active_phrases() -> Option<&'static HashMap<String, String>> {
    match language() {
        AppLanguage::Zh => Some(&HANS),
        AppLanguage::ZhHant => Some(&HANT),
        AppLanguage::Ja => Some(&JA),
        AppLanguage::Ko => Some(&KO),
        AppLanguage::Fr => Some(&FR),
        AppLanguage::De => Some(&DE),
        AppLanguage::Es => Some(&ES),
        AppLanguage::PtBr => Some(&PT_BR),
        AppLanguage::Ru => Some(&RU),
        AppLanguage::It => Some(&IT),
        AppLanguage::En | AppLanguage::System => None,
    }
}

/// "resets 3h 20m" / "resets in 2d 6h". Compact times become "3小时20分后重置".
pub(in crate::tui) fn reset_line(raw: &str) -> String {
    let Some(time) = raw.strip_prefix("resets in ").or_else(|| raw.strip_prefix("resets ")) else {
        return tr(raw).into_owned();
    };
    let Some(table) = active_phrases() else { return raw.to_owned() };
    if !std::ptr::eq(table, &raw const *HANS) && !std::ptr::eq(table, &raw const *HANT) {
        return if compact_time_in(time, table).is_some() {
            translate_with("resets in {time}", table).replace("{time}", time)
        } else {
            format!("{} {time}", translate_with("resets", table))
        };
    }
    match compact_time_in(time, table) {
        Some(spoken) => format!("{spoken}{}", translate_with("after reset", table)),
        None => format!("{} {time}", translate_with("resets", table)),
    }
}

/// "3h 20m", "2d 6h", "45m", on the Simplified table. The live reset line uses the active table.
#[cfg(test)]
fn compact_time(time: &str) -> Option<String> {
    compact_time_in(time, &HANS)
}

fn compact_time_in(time: &str, table: &HashMap<String, String>) -> Option<String> {
    let mut spoken = String::new();
    let mut matched = false;
    for token in time.split(' ') {
        let mut chars = token.chars();
        let unit = chars.next_back()?;
        let n: u32 = chars.as_str().parse().ok()?;
        let word = match unit {
            'd' => translate_with("day unit", table),
            'h' => translate_with("hour unit", table),
            'm' => translate_with("minute unit", table),
            _ => return None,
        };
        matched = true;
        if n == 0 {
            continue;
        }
        spoken.push_str(&n.to_string());
        spoken.push_str(word.as_ref());
    }
    if !matched {
        return None;
    }
    if spoken.is_empty() {
        spoken = format!("0{}", translate_with("minute unit", table));
    }
    Some(spoken)
}

/// Fills a template's `{key}`s in one pass: a device named "{code}" stays as written.
pub(in crate::tui) fn fill(template: &str, values: &[(&str, &str)]) -> String {
    let values = values.iter().map(|(key, value)| (format!("{{{key}}}"), (*value).to_owned())).collect();
    substitute(template, &values)
}

/// An exact chrome phrase. Chat text that is not one of those phrases stays as written.
pub(in crate::tui) fn tr(text: &str) -> Cow<'_, str> {
    match active_phrases() {
        Some(table) => translate_with(text, table),
        None => Cow::Borrowed(text),
    }
}

/// The keys a page takes, "↑↓ scroll · esc close", in the terminal's language. A key stands for itself and what it does is
/// a phrase, the apps' own button label where there is one: `esc close` says `Close`. A part without a key ("type a
/// name") is a phrase of its own.
pub(in crate::tui) fn keys(line: &str) -> String {
    let Some(table) = active_phrases() else { return line.to_owned() };
    line.split(" · ").map(|part| key_hint(part, table)).collect::<Vec<_>>().join(" · ")
}

fn key_hint(part: &str, table: &HashMap<String, String>) -> String {
    if let Some(phrase) = phrase_of(table, part) {
        return phrase.clone();
    }
    let Some((key, action)) = part.split_once(' ') else { return part.to_owned() };
    let label = first_letter(action, char::to_uppercase);
    match phrase_of(table, &label) {
        Some(phrase) if label != action => format!("{key} {}", as_action(phrase)),
        Some(phrase) => format!("{key} {phrase}"),
        None => part.to_owned(),
    }
}

/// A button's label after its key: "Fermer" is "fermer" there. German keeps its capitals, and where words have none a
/// letter that leads is a name's.
fn as_action(label: &str) -> String {
    let small =
        matches!(language(), AppLanguage::Fr | AppLanguage::Es | AppLanguage::PtBr | AppLanguage::Ru | AppLanguage::It);
    if small && !label.chars().nth(1).is_some_and(char::is_uppercase) {
        first_letter(label, char::to_lowercase)
    } else {
        label.to_owned()
    }
}

/// `text` with its first letter changed.
pub(in crate::tui) fn first_letter<I: Iterator<Item = char>>(text: &str, change: impl Fn(char) -> I) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| change(first).chain(letters).collect())
}

/// Whether `text` is this app's own, in any of its languages: a phrase with a number in each of its gaps ("2 connected"
/// is "%d connected"), or a line of keys with what each does. Phrases that only stand side by side (a command's name
/// before what it does) are not: the last of them may be cut.
#[cfg(test)]
pub(in crate::tui) fn is_own(text: &str) -> bool {
    /// `words` with each number in them as 0, and a phrase's gaps too.
    fn counted(words: &str) -> Cow<'_, str> {
        static GAP: LazyLock<regex::Regex> =
            LazyLock::new(|| regex::Regex::new(r"\{\w+\}|%(\d+\$)?[@d]|\d+([.,]\d+)*").expect("a valid pattern"));
        GAP.replace_all(words, "0")
    }
    static PHRASES: LazyLock<std::collections::HashSet<Cow<'_, str>>> = LazyLock::new(|| {
        let tables = [&*HANS, &*HANT, &*JA, &*KO, &*FR, &*DE, &*ES, &*PT_BR, &*RU, &*IT];
        tables.into_iter().flatten().flat_map(|(key, phrase)| [counted(key), counted(phrase)]).collect()
    });
    let phrase = |words: &str| PHRASES.contains(&counted(words));
    // One letter of another alphabet is a word: "새 세션" is "New session".
    let letter = |key: &str| key.chars().count() < 2 && key.chars().all(|c| c.is_ascii() || !c.is_alphanumeric());
    let one = |key: &str| {
        let key = key.trim_start_matches(['^', '⇧']);
        matches!(key, "esc" | "tab" | "space") || (key != "·" && letter(key)) || key.chars().all(|c| "←→↑↓".contains(c))
    };
    let mut keys = phrase(text);
    text.split(" · ").all(|part| {
        let does = part.split(' ').skip_while(|word| word.split(['/', '–']).all(one)).collect::<Vec<_>>().join(" ");
        let label = (does.len() < part.len()).then(|| first_letter(&does, char::to_uppercase));
        keys |= label.is_some();
        phrase(part) || label.is_some_and(|label| label.is_empty() || phrase(&label))
    }) && keys
}

/// One piece of a phrase key such as "Runs the official installer on {name}."
struct Piece {
    literal: Option<String>,
    token: Option<String>,
}

struct Template {
    key: String,
    pieces: Vec<Piece>,
    /// How much text it has of its own.
    literal: usize,
    /// Whether that text has several lines.
    several: bool,
}

/// Phrase keys that already contain `{token}` slots, longest fixed text first.
static TEMPLATES: LazyLock<Vec<Template>> = LazyLock::new(|| {
    let mut out = Vec::new();
    for key in HANS.keys() {
        let Some(pieces) = parse_template(key) else { continue };
        let literal: usize = pieces.iter().map(|piece| piece.literal.as_ref().map_or(0, String::len)).sum();
        if literal < 6 {
            continue;
        }
        out.push(Template { key: key.clone(), pieces, literal, several: key.contains('\n') });
    }
    out.sort_by(|a, b| b.literal.cmp(&a.literal).then(b.key.len().cmp(&a.key.len())));
    out
});

/// `{name}` and the same shape. A `{` that is not a slot makes the key unusable as a template.
fn parse_template(template: &str) -> Option<Vec<Piece>> {
    let mut pieces = Vec::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        if open > 0 {
            pieces.push(Piece { literal: Some(rest[..open].to_owned()), token: None });
        }
        let close = rest[open..].find('}')?;
        let token = &rest[open..=open + close];
        let name = &token[1..token.len() - 1];
        if name.is_empty()
            || !name.chars().all(|c| c.is_ascii_alphanumeric())
            || pieces.last().is_some_and(|piece| piece.token.is_some())
        {
            return None;
        }
        pieces.push(Piece { literal: None, token: Some(token.to_owned()) });
        rest = &rest[open + close + 1..];
    }
    if !rest.is_empty() {
        pieces.push(Piece { literal: Some(rest.to_owned()), token: None });
    }
    pieces.iter().any(|piece| piece.token.is_some()).then_some(pieces)
}

fn phrase_of<'a>(table: &'a HashMap<String, String>, key: &str) -> Option<&'a String> {
    // Only Traditional retains the legacy Simplified fallback; other languages keep English.
    table.get(key).or_else(|| if std::ptr::eq(table, &raw const *HANT) { HANS.get(key) } else { None })
}

/// How many lines of a text are looked up one by one: what has more is an agent's words or a program's output.
const MAX_LINES: usize = 40;

/// The phrase of a text: its own, or its lines' one by one, until a phrase of several lines has all that is left
/// (`Instructions:\n{text}`). What fills an app-owned slot is looked up the same way, two slots deep (`depth`).
fn phrase_at(text: &str, table: &HashMap<String, String>, depth: u8) -> Option<String> {
    let mut shown = Vec::new();
    let mut known = false;
    let mut rest = text;
    loop {
        let left = whole(rest, table, depth);
        let next = if left.is_none() && shown.len() < MAX_LINES { rest.split_once('\n') } else { None };
        let Some((line, others)) = next else {
            known |= left.is_some();
            shown.push(left.unwrap_or_else(|| rest.to_owned()));
            return known.then(|| shown.join("\n"));
        };
        let said = whole(line, table, depth);
        known |= said.is_some();
        shown.push(said.unwrap_or_else(|| line.to_owned()));
        rest = others;
    }
}

/// What fills an app-owned slot: a list of phrases is translated item by item ("Name, Model"), anything else as a text.
fn slot(value: &str, table: &HashMap<String, String>, depth: u8) -> Option<String> {
    let list = ["; ", ", "].into_iter().filter(|separator| value.contains(separator)).find_map(|separator| {
        let said: Option<Vec<_>> = value.split(separator).map(|item| whole(item, table, depth)).collect();
        said.map(|items| items.join(separator))
    });
    list.or_else(|| phrase_at(value, table, depth))
}

/// A text's own phrase, or the `{token}` phrase the host or a view filled in to make it. Only a phrase of several lines
/// makes a text of several: what follows any other on the next line is another sentence.
fn whole(text: &str, table: &HashMap<String, String>, depth: u8) -> Option<String> {
    if let Some(own) = phrase_of(table, text) {
        return Some(own.clone());
    }
    if depth == 3 {
        return None;
    }
    let several = text.contains('\n');
    for template in TEMPLATES.iter().filter(|template| template.several == several) {
        let Some(caps) = captures(text, &template.pieces) else { continue };
        let Some(phrase) = phrase_of(table, &template.key) else { continue };
        let mut values = HashMap::new();
        for (token, value) in caps {
            // Only app-owned UI slots translate recursively; names and free text stay verbatim.
            let localizable = matches!(
                token.as_str(),
                "{hint}"
                    | "{error}"
                    | "{setup}"
                    | "{kind}"
                    | "{when}"
                    | "{status}"
                    | "{reason}"
                    | "{shortcut}"
                    | "{changes}"
                    | "{tool}"
            );
            let shown = if localizable { slot(&value, table, depth + 1) } else { None };
            values.insert(token, shown.unwrap_or(value));
        }
        return Some(substitute(phrase, &values));
    }
    None
}

/// Substitute once, so a name containing another slot's spelling stays literal.
fn substitute(phrase: &str, values: &HashMap<String, String>) -> String {
    let mut result = String::new();
    for piece in phrase.split_inclusive('}') {
        let Some(open) = piece.rfind('{') else {
            result.push_str(piece);
            continue;
        };
        result.push_str(&piece[..open]);
        let token = &piece[open..];
        result.push_str(values.get(token).map_or(token, String::as_str));
    }
    result
}

/// A count holds only a number, so "…the host service isn't installed" never fills "{count} installed".
fn number_shaped(value: &str) -> bool {
    value.bytes().all(|b| b.is_ascii_digit() || b == b',' || b == b'.')
}

/// A version slot holds only a version ("2.47.0", "2.47.0-dev"), so "You have reached your limit."
/// never fills "You have {version}.".
fn version_shaped(value: &str) -> bool {
    let (core, suffix) = value.split_once('-').map_or((value, None), |(core, suffix)| (core, Some(suffix)));
    core.split('.').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        && suffix
            .is_none_or(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.'))
}

fn captures(text: &str, pieces: &[Piece]) -> Option<Vec<(String, String)>> {
    let mut pos = 0;
    let mut caps = Vec::new();
    for (index, piece) in pieces.iter().enumerate() {
        if let Some(literal) = &piece.literal {
            if !text[pos..].starts_with(literal) {
                return None;
            }
            pos += literal.len();
            continue;
        }
        let token = piece.token.as_deref()?;
        let end = if let Some(next) = pieces.get(index + 1).and_then(|next| next.literal.as_deref()) {
            let rel = text[pos..].find(next)?;
            if rel == 0 {
                return None;
            }
            pos + rel
        } else if pos >= text.len() {
            return None;
        } else {
            text.len()
        };
        let value = &text[pos..end];
        if (token == "{version}" && !version_shaped(value))
            || (matches!(token, "{count}" | "{unread}" | "{cap}") && !number_shaped(value))
        {
            return None;
        }
        caps.push((token.to_owned(), value.to_owned()));
        pos = end;
    }
    (pos == text.len()).then_some(caps)
}

#[cfg(test)]
fn translate(text: &str, chinese: bool) -> Cow<'_, str> {
    if chinese { translate_with(text, &HANS) } else { Cow::Borrowed(text) }
}

fn translate_with<'a>(text: &'a str, table: &HashMap<String, String>) -> Cow<'a, str> {
    if let Some(phrase) = phrase_at(text, table, 0) {
        return Cow::Owned(phrase);
    }
    let trimmed = text.trim();
    if trimmed == text {
        return Cow::Borrowed(text);
    }
    phrase_at(trimmed, table, 0).map_or(Cow::Borrowed(text), Cow::Owned)
}

/// The choice shown beside the palette row.
pub(in crate::tui) fn language_title() -> Cow<'static, str> {
    match preference() {
        AppLanguage::Zh => Cow::Borrowed("简体中文"),
        AppLanguage::ZhHant => Cow::Borrowed("繁體中文"),
        AppLanguage::En => Cow::Borrowed("English"), // interface-text-ok: the language's own name
        AppLanguage::Ja => Cow::Borrowed("日本語"),
        AppLanguage::Ko => Cow::Borrowed("한국어"),
        AppLanguage::Fr => Cow::Borrowed("Français"),
        AppLanguage::De => Cow::Borrowed("Deutsch"),
        AppLanguage::Es => Cow::Borrowed("Español"),
        AppLanguage::PtBr => Cow::Borrowed("Português (Brasil)"),
        AppLanguage::Ru => Cow::Borrowed("Русский"),
        AppLanguage::It => Cow::Borrowed("Italiano"),
        AppLanguage::System => tr("Follow system"),
    }
}

/// Cycle all supported languages and keep the choice for the next run.
pub(in crate::tui) fn cycle_language() -> Cow<'static, str> {
    set_preference(preference().next());
    language_title()
}

/// Sets the language for the test running on this thread only; returns the previous one's identifier to put back.
#[cfg(test)]
pub(in crate::tui) fn set_language(identifier: &str) -> &'static str {
    set_preference(AppLanguage::parse(identifier)).stored()
}

#[cfg(test)]
#[path = "l10n_tests.rs"]
mod registration_tests;
