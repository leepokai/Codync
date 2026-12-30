/// One line of text in a field that wraps, as a group's name is: a line break never stays in it.
public enum OneLine {
    /// The text with each run of line breaks as one space, and none at its ends.
    public static func text(_ text: String) -> String {
        text.split(whereSeparator: \.isNewline).joined(separator: " ")
    }

    /// What an edit leaves in the field; nil for a Return typed into it, which changes nothing and ends the typing.
    public static func edited(_ old: String, to new: String) -> String? {
        new != old && new.filter { !$0.isNewline } == old ? nil : text(new)
    }
}
