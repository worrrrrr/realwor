//! Cascade and computed-style foundation.
//!
//! The resolver combines author rules, specificity, source order, `!important`
//! and inline style declarations. It also applies a small user-agent display
//! table and inheritance for common inherited properties. Values are kept as
//! source text until the value parser/layout milestones.

use std::collections::HashMap;

use crate::css::{parse_inline_style, Stylesheet};
use crate::dom::{Document, NodeId, NodeKind};

/// Inherited properties handled by this milestone.
const INHERITED_PROPERTIES: &[&str] = &[
    "color",
    "font-family",
    "font-size",
    "font-style",
    "font-weight",
    "letter-spacing",
    "line-height",
    "text-align",
    "visibility",
    "white-space",
    "cursor",
];

/// A computed style map for one element or document node.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ComputedStyle {
    properties: HashMap<String, String>,
}

impl ComputedStyle {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, property: &str) -> Option<&str> {
        self.properties.get(property).map(String::as_str)
    }

    pub fn contains(&self, property: &str) -> bool {
        self.properties.contains_key(property)
    }

    pub fn set(&mut self, property: impl Into<String>, value: impl Into<String>) {
        self.properties.insert(property.into(), value.into());
    }

    pub fn properties(&self) -> &HashMap<String, String> {
        &self.properties
    }

    pub fn display(&self) -> &str {
        self.get("display").unwrap_or("inline")
    }
}

/// Resolves stylesheets against a [`Document`].
#[derive(Debug, Clone, Default)]
pub struct StyleResolver {
    stylesheet: Stylesheet,
}

impl StyleResolver {
    pub fn new(stylesheet: Stylesheet) -> Self {
        Self { stylesheet }
    }

    pub fn from_css(css: &str) -> Self {
        Self::new(Stylesheet::parse(css))
    }

    pub fn stylesheet(&self) -> &Stylesheet {
        &self.stylesheet
    }

    /// Compute styles for every node in document order.
    pub fn compute(&self, document: &Document) -> HashMap<NodeId, ComputedStyle> {
        let mut styles = HashMap::new();
        self.resolve_node(document, document.root(), None, &mut styles);
        styles
    }

    fn resolve_node(
        &self,
        document: &Document,
        node: NodeId,
        parent_style: Option<&ComputedStyle>,
        styles: &mut HashMap<NodeId, ComputedStyle>,
    ) {
        let mut style = self.compute_node_style(document, node);

        for property in INHERITED_PROPERTIES {
            if !style.contains(property) {
                if let Some(parent) = parent_style {
                    if let Some(value) = parent.get(property) {
                        style.set(*property, value.to_string());
                    }
                }
            }
        }

        if !style.contains("display") {
            style.set("display", default_display(document, node));
        }

        styles.insert(node, style.clone());
        for &child in document.children(node) {
            self.resolve_node(document, child, Some(&style), styles);
        }
    }

    fn compute_node_style(&self, document: &Document, node: NodeId) -> ComputedStyle {
        let NodeKind::Element { .. } = &document.node(node).kind else {
            return ComputedStyle::default();
        };

        let mut candidates = Vec::new();
        let mut order = 0usize;
        for rule in &self.stylesheet.rules {
            for selector in &rule.selectors {
                if !selector.matches(document, node) {
                    continue;
                }
                let specificity = selector.specificity();
                for declaration in &rule.declarations {
                    candidates.push(Candidate {
                        important: declaration.important,
                        specificity: Specificity {
                            inline: false,
                            ids: specificity.0,
                            classes: specificity.1,
                            types: specificity.2,
                        },
                        order,
                        property: declaration.property.clone(),
                        value: declaration.value.clone(),
                    });
                    order += 1;
                }
            }
        }

        if let Some(inline) = document.attribute(node, "style") {
            for declaration in parse_inline_style(inline) {
                candidates.push(Candidate {
                    important: declaration.important,
                    specificity: Specificity {
                        inline: true,
                        ids: 0,
                        classes: 0,
                        types: 0,
                    },
                    order,
                    property: declaration.property,
                    value: declaration.value,
                });
                order += 1;
            }
        }

        candidates
            .sort_by_key(|candidate| (candidate.important, candidate.specificity, candidate.order));

        let mut style = ComputedStyle::default();
        for candidate in candidates {
            style.set(candidate.property, candidate.value);
        }
        style
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Candidate {
    important: bool,
    specificity: Specificity,
    order: usize,
    property: String,
    value: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Specificity {
    inline: bool,
    ids: u32,
    classes: u32,
    types: u32,
}

fn default_display(document: &Document, node: NodeId) -> &'static str {
    match &document.node(node).kind {
        NodeKind::Document => "block",
        NodeKind::Element { name, .. } => match name.as_str() {
            "html" | "body" | "div" | "p" | "section" | "article" | "header" | "footer"
            | "main" | "nav" | "aside" | "ul" | "ol" | "blockquote" | "pre" | "h1" | "h2"
            | "h3" | "h4" | "h5" | "h6" => "block",
            "li" => "list-item",
            "table" => "table",
            "tr" => "table-row",
            "td" | "th" => "table-cell",
            "head" | "script" | "style" | "title" | "meta" | "link" => "none",
            _ => "inline",
        },
        _ => "inline",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom::Document;

    fn style_for(html: &str, css: &str, _tag: &str) -> (Document, HashMap<NodeId, ComputedStyle>) {
        let document = Document::parse(html).unwrap();
        let styles = StyleResolver::from_css(css).compute(&document);
        (document, styles)
    }

    #[test]
    fn cascade_uses_specificity_and_source_order() {
        let (document, styles) = style_for(
            "<div id=\"app\" class=\"box\"><p class=\"note\">Hello</p></div>",
            "div { color: blue; } .box { color: red; } #app { color: green; }",
            "div",
        );
        let div = document.find_first("div").unwrap();
        assert_eq!(styles[&div].get("color"), Some("green"));

        let (document, styles) = style_for(
            "<p class=\"note\">Hello</p>",
            "p { color: blue; } p { color: red; }",
            "p",
        );
        let p = document.find_first("p").unwrap();
        assert_eq!(styles[&p].get("color"), Some("red"));
    }

    #[test]
    fn important_and_inline_style_override_normal_rules() {
        let (document, styles) = style_for(
            "<p class=\"note\" style=\"color: orange\">Hello</p>",
            "p { color: blue !important; } .note { color: red; }",
            "p",
        );
        let p = document.find_first("p").unwrap();
        // important author rule beats a normal inline declaration
        assert_eq!(styles[&p].get("color"), Some("blue"));

        let (document, styles) = style_for(
            "<p style=\"color: orange\">Hello</p>",
            "p { color: blue; }",
            "p",
        );
        let p = document.find_first("p").unwrap();
        assert_eq!(styles[&p].get("color"), Some("orange"));
    }

    #[test]
    fn child_and_descendant_selectors_match_ancestors() {
        let (document, styles) = style_for(
            "<div id=\"app\"><section><p class=\"note\">Hello</p></section></div>",
            "#app .note { color: green; } #app > p { color: red; } section > p { font-size: 20px; }",
            "p",
        );
        let p = document.find_first("p").unwrap();
        assert_eq!(styles[&p].get("color"), Some("green"));
        assert_eq!(styles[&p].get("font-size"), Some("20px"));
    }

    #[test]
    fn inherited_properties_flow_to_children() {
        let (document, styles) = style_for(
            "<div><span>Hello</span></div>",
            "div { color: purple; font-family: serif; } span { font-size: 14px; }",
            "span",
        );
        let span = document.find_first("span").unwrap();
        assert_eq!(styles[&span].get("color"), Some("purple"));
        assert_eq!(styles[&span].get("font-family"), Some("serif"));
        assert_eq!(styles[&span].get("font-size"), Some("14px"));
    }

    #[test]
    fn default_display_table_is_applied() {
        let document = Document::parse("<div>hi</div><span>yo</span><script></script>").unwrap();
        let styles = StyleResolver::default().compute(&document);
        let div = document.find_first("div").unwrap();
        let span = document.find_first("span").unwrap();
        let script = document.find_first("script").unwrap();
        assert_eq!(styles[&div].display(), "block");
        assert_eq!(styles[&span].display(), "inline");
        assert_eq!(styles[&script].display(), "none");
    }
}
