//! A refusal that names why for analytics: its `category` goes in an event's `error`, its message only to whoever
//! asked, so the event never carries what the message holds (a path, what a server said).

/// A refused call, with why for analytics (`category`). Each module that returns one lists its categories.
#[derive(Debug)]
pub struct Refused {
    pub category: &'static str,
    message: String,
}

impl Refused {
    pub fn error(category: &'static str, message: impl Into<String>) -> anyhow::Error {
        Self { category, message: message.into() }.into()
    }
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Refused {}

/// `error`'s category when it is a [`Refused`], else what it ran into as `errors::cause` names it (`actor_gone`,
/// `sqlite:<code>`, `serde`), else `other`.
pub fn category(error: &anyhow::Error) -> &'static str {
    error.downcast_ref::<Refused>().map_or_else(|| super::errors::cause(error), |refused| refused.category)
}
