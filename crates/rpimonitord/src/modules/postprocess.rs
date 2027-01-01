use crate::config::contribution::{ConfigContribution, ResolveContext};
use crate::config::tree::Tree;

pub struct PostprocessContribution;

impl ConfigContribution for PostprocessContribution {
    fn name(&self) -> &'static str {
        "postprocess"
    }

    fn apply_defaults(&self, _tree: &mut Tree, _context: &ResolveContext) {}
}
