pub mod effective;
pub mod loader;
pub mod tree;

pub(crate) fn is_legacy_falsy_text(text: &str) -> bool {
    text.is_empty() || text == "0"
}
