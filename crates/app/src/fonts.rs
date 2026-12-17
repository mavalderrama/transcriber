//! The fonts there are, by family: GPUI only lists them style by style.
use std::sync::LazyLock;

/// The families on this computer, in order.
pub static HERE: LazyLock<Vec<String>> = LazyLock::new(|| in_order(crate::platform::font_families()));

/// Each family once, by name, without the system's hidden ones.
fn in_order(mut names: Vec<String>) -> Vec<String> {
    names.retain(|n| !n.starts_with('.'));
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    names
}

/// The families in a font's file; none if it's damaged.
pub fn in_file(bytes: &[u8]) -> Vec<String> {
    let Ok(face) = ttf_parser::Face::parse(bytes, 0) else { return vec![] };
    let family = [ttf_parser::name_id::FAMILY, ttf_parser::name_id::TYPOGRAPHIC_FAMILY];
    let names = face.names().into_iter().filter(|n| family.contains(&n.name_id));
    let mut names: Vec<String> = names.filter_map(|n| n.to_string()).collect();
    names.sort();
    names.dedup();
    names
}

#[cfg(test)]
mod tests {
    use super::{HERE, in_file, in_order};

    #[test]
    fn each_family_is_listed_once_in_order_without_the_hidden_ones() {
        let found = ["Segoe UI", "arial", ".SF NS", "Georgia", "Segoe UI", "Arial", "Georgia"];
        let listed = in_order(found.iter().map(|&n| n.to_owned()).collect());
        assert_eq!(listed, ["arial", "Arial", "Georgia", "Segoe UI"]);
    }

    #[test]
    fn families_are_listed_as_they_are_asked_for() {
        let names: &[&str] =
            if cfg!(windows) { &["Consolas", "Segoe UI", "Georgia"] } else { &["Menlo", "Charter", "Georgia"] };
        for &name in names {
            assert!(HERE.iter().any(|f| f == name), "{name}");
        }
        assert!(in_file(b"OTTO and nothing else").is_empty());
        if let Ok(font) = std::fs::read("/System/Library/Fonts/Supplemental/Georgia.ttf") {
            assert_eq!(in_file(&font), ["Georgia"]);
        }
    }
}
