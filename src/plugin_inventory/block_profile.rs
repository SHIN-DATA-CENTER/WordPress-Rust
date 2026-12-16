//! Opt-in structural comparison of stored block delimiters with a single
//! candidate native manifest. Do not record identifiers, values or source text.
use crate::{
    blocks::{self, Block},
    extensions::Registry,
};
use serde::Serialize;

#[derive(Default, Serialize)]
pub(crate) struct Audit {
    inspected_items: usize,
    oversized_items: usize,
    unparsed_items: usize,
    items_with_namespaced_blocks: usize,
    namespaced_instances: usize,
    unregistered: usize,
    nested_children: usize,
    unsupported_attributes: usize,
    needs_runtime_context: usize,
    different_post_type: usize,
    structural_candidates: usize,
    has_saved_fallback: usize,
}

impl Audit {
    pub(crate) fn inspect(&mut self, registry: &Registry, kind: &str, content: &str) {
        if content.len() > 1024 * 1024 {
            self.oversized_items += 1;
            return;
        }
        let Ok(tree) = blocks::tree(content) else {
            self.unparsed_items += 1;
            return;
        };
        self.inspected_items += 1;
        let before = self.namespaced_instances;
        let contextual = !matches!(kind, "post" | "page") && !registry.types.contains_key(kind);
        self.walk(registry, kind, &tree, contextual);
        self.items_with_namespaced_blocks += usize::from(self.namespaced_instances > before);
    }

    fn walk(&mut self, registry: &Registry, kind: &str, tree: &[Block], contextual: bool) {
        for node in tree {
            let Block::Part {
                kind: name,
                attrs,
                inner,
            } = node
            else {
                continue;
            };
            let nested = inner.iter().any(|node| matches!(node, Block::Part { .. }));
            if name.contains('/') {
                self.namespaced_instances += 1;
                self.has_saved_fallback += usize::from(
                    inner
                        .iter()
                        .any(|node| matches!(node,Block::Text(text) if !text.trim().is_empty())),
                );
                if registry.block(name).is_none() {
                    self.unregistered += 1;
                } else if nested {
                    self.nested_children += 1;
                } else if let Some(target) = registry.block_attributes(name, attrs) {
                    if contextual {
                        self.needs_runtime_context += 1;
                    } else if target != kind {
                        self.different_post_type += 1;
                    } else {
                        self.structural_candidates += 1;
                    }
                } else {
                    self.unsupported_attributes += 1;
                }
            }
            if nested {
                let inherited = contextual
                    || matches!(
                        name.as_str(),
                        "query"
                            | "post-template"
                            | "comment-template"
                            | "comments"
                            | "block"
                            | "template-part"
                    );
                self.walk(registry, kind, inner, inherited);
            }
        }
    }
}
