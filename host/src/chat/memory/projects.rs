//! The topic folders a bot's projects keep their notes in ([design](../../../../docs/design/bot-memory.md)): each
//! project's slug, the project a folder is in, and the line the opening and dreaming tell them with.

use std::path::Path;

/// The cross-topic folders at the top of a layer, which no project's topic folder may be named; nor may it be named
/// like a folder about the user (`codync_mem::files::about_you`), whose notes a bot's own layer refuses.
const TOP_FOLDERS: &[&str] = &["feedback", "reference"];

/// Each project with the slug of its topic folder (`<slug>/`, the folder its notes go in): the project folder's own
/// name, lowercase-with-dashes; a later project of the same name, or one named like a cross-topic folder
/// (`feedback/`, `reference/`), gets `-2`, `-3`…
pub fn slugs(projects: &[String]) -> Vec<(&str, String)> {
    let mut slugs: Vec<(&str, String)> = Vec::new();
    for project in projects {
        let name = Path::new(project).file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        let base: String = name
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("-");
        let base = if base.is_empty() { "project".to_owned() } else { base };
        let mut slug = base.clone();
        for n in 2.. {
            if !TOP_FOLDERS.contains(&slug.as_str())
                && !codync_mem::files::about_you(&slug)
                && !slugs.iter().any(|(_, taken)| *taken == slug)
            {
                break;
            }
            slug = format!("{base}-{n}");
        }
        slugs.push((project, slug));
    }
    slugs
}

/// The slug of the project `cwd` is in, among `slugs`.
pub fn of<'a>(slugs: &'a [(&str, String)], cwd: &str) -> Option<&'a str> {
    slugs.iter().find(|(project, _)| Path::new(cwd).starts_with(project)).map(|(_, slug)| slug.as_str())
}

/// Where each project keeps its notes, and how `MEMORY.md` groups lines by topic; `None` without projects.
pub fn line(slugs: &[(&str, String)]) -> Option<String> {
    if slugs.is_empty() {
        return None;
    }
    let each: Vec<String> = slugs.iter().map(|(project, slug)| format!("{project} → {slug}/")).collect();
    Some(format!(
        "Your projects' topic folders: {}. In MEMORY.md, lines about one topic go under its \"## <topic>\" heading.",
        each.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    #[test]
    fn each_project_gets_a_folder_named_after_it() {
        let projects = ["/Users/k/Codync", "/w/My App", "/x/codync", "/y/reference", "/z/Health"].map(String::from);
        let slugs = super::slugs(&projects);
        let names: Vec<&str> = slugs.iter().map(|(_, s)| s.as_str()).collect();
        assert_eq!(
            names,
            ["codync", "my-app", "codync-2", "reference-2", "health-2"],
            "never a cross-topic folder's name, nor one about the user"
        );
        assert_eq!(super::of(&slugs, "/w/My App/src"), Some("my-app"));
        assert_eq!(super::of(&slugs, "/elsewhere"), None);
        let line = super::line(&slugs).expect("a line");
        assert!(line.contains("/Users/k/Codync → codync/") && line.contains("## <topic>"), "{line}");
    }
}
