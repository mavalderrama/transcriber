//! Spanish if the system prefers it, English otherwise.
use std::sync::LazyLock;

static SPANISH: LazyLock<bool> = LazyLock::new(|| {
    std::env::var("TRANSCRIBER_LANG").unwrap_or_else(|_| crate::platform::preferred_language()).starts_with("es")
});

/// The text for the system's language, in the system's words.
pub fn tr(spanish: &'static str, english: &'static str) -> &'static str {
    crate::platform::wording(if *SPANISH { spanish } else { english })
}

/// A keyboard shortcut as this system writes it, from how macOS does.
pub fn keys(mac: &'static str) -> &'static str {
    crate::platform::wording(mac)
}

/// Replaces `{}` in a translated text.
pub fn fill(text: &str, value: impl std::fmt::Display) -> String {
    text.replacen("{}", &value.to_string(), 1)
}

/// A file size, with the system language's decimal separator.
pub fn size(bytes: u64) -> String {
    let mb = bytes as f64 / 1e6;
    let text = if mb >= 1000.0 { format!("{:.2} GB", mb / 1000.0) } else { format!("{mb:.0} MB") };
    if *SPANISH { text.replace('.', ",") } else { text }
}
