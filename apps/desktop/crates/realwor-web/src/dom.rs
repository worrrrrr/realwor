//! Document Object Model and initial HTML tree builder.

use std::collections::HashMap;
use std::fmt;

use crate::html::{decode_entities, tokenize, Attribute, HtmlError, Token};
use crate::image::ImageStatus;
use crate::url::{Url, UrlError};

pub type NodeId = usize;

/// Why an `<a href>` (or another URL reference) could not be resolved to an
/// HTTP(S) URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkError {
    /// The reference was relative and the document has no base URL.
    MissingBase,
    /// The reference has a scheme other than `http` or `https` (for example
    /// `mailto:`, `javascript:`, `data:` or `ftp:`). Navigation to it is not
    /// supported by this engine.
    UnsupportedScheme(String),
    /// The reference looked like an HTTP(S) URL but could not be parsed.
    InvalidUrl(UrlError),
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingBase => write!(f, "relative link needs a base URL"),
            Self::UnsupportedScheme(scheme) => {
                write!(
                    f,
                    "unsupported link scheme '{scheme}': only http and https are supported"
                )
            }
            Self::InvalidUrl(error) => write!(f, "invalid link URL: {error}"),
        }
    }
}

impl std::error::Error for LinkError {}

/// Resolve a link reference against an optional base URL.
///
/// Relative references (including `#fragment`, `?query` and protocol-relative
/// `//host/path` references) are resolved against `base` with
/// [`Url::join`]. Absolute `http`/`https` references are parsed directly. Any
/// other scheme is reported as [`LinkError::UnsupportedScheme`]; a relative
/// reference without a base is [`LinkError::MissingBase`]. The engine never
/// invents a network target for unsupported schemes.
pub fn resolve_link(base: Option<&Url>, href: &str) -> Result<Url, LinkError> {
    let reference = href.trim();
    if let Some(scheme) = reference_scheme(reference) {
        if scheme != "http" && scheme != "https" {
            return Err(LinkError::UnsupportedScheme(scheme));
        }
        return Url::parse(reference).map_err(LinkError::InvalidUrl);
    }
    let Some(base) = base else {
        return Err(LinkError::MissingBase);
    };
    base.join(reference).map_err(|error| match error {
        UrlError::UnsupportedScheme(scheme) => LinkError::UnsupportedScheme(scheme),
        other => LinkError::InvalidUrl(other),
    })
}

/// Like [`resolve_link`], but returns the serialized absolute URL.
pub fn resolve_link_target(base: Option<&Url>, href: &str) -> Result<String, LinkError> {
    resolve_link(base, href).map(|url| url.as_string())
}

/// Return the lowercased URL scheme when `input` starts with a syntactically
/// valid scheme (`ALPHA *( ALPHA / DIGIT / "+" / "-" / "." ) ":"`).
fn reference_scheme(input: &str) -> Option<String> {
    let input = input.trim();
    let colon = input.find(':')?;
    let scheme = &input[..colon];
    let mut characters = scheme.chars();
    let first = characters.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    if !characters.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.')) {
        return None;
    }
    Some(scheme.to_ascii_lowercase())
}

/// One `<a href>` element and its resolved target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub node: NodeId,
    /// The raw `href` attribute (entity-decoded, not resolved).
    pub href: String,
    /// The absolute HTTP(S) URL, or why the reference cannot be navigated to.
    pub resolved: Result<String, LinkError>,
}

impl Link {
    /// The resolved absolute URL, if the reference is navigable.
    pub fn url(&self) -> Option<&str> {
        self.resolved.as_deref().ok()
    }
}

/// A navigation request queued by a script (`location.href = ...`,
/// `location.assign(...)`) or by activating an `<a href>` element. The host
/// decides what to do with it; the engine itself never fetches it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavigationRequest {
    /// The original reference as written by the script or the `href` attribute.
    pub href: String,
    /// The target resolved against the document's base URL at queue time.
    pub resolved: Result<String, LinkError>,
}

impl NavigationRequest {
    /// The resolved absolute URL, if the request is navigable.
    pub fn url(&self) -> Option<&str> {
        self.resolved.as_deref().ok()
    }
}

/// Property state for form controls that can differ from their attributes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct ControlState {
    /// Dirty `value` of a text-like `<input>`.
    value: Option<String>,
    /// Dirty checkedness of a checkbox or radio button.
    checked: Option<bool>,
    /// Dirty selectedness of an `<option>`.
    selected: Option<bool>,
}

/// One node in a document tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub kind: NodeKind,
    pub children: Vec<NodeId>,
    pub parent: Option<NodeId>,
}

/// Kind and payload of a DOM node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeKind {
    Document,
    Doctype(String),
    Element {
        name: String,
        attributes: Vec<Attribute>,
    },
    Text(String),
    Comment(String),
}

/// A parsed document stored in a flat arena.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    nodes: Vec<Node>,
    root: NodeId,
    /// Per-`<img>` load results keyed by node id. Filled by
    /// [`crate::page::PageLoader`]; empty for documents parsed directly.
    image_statuses: HashMap<NodeId, ImageStatus>,
    /// Base URL used to resolve relative links and navigation requests. Filled
    /// by [`crate::page::PageLoader`] from the final URL after redirects.
    base_url: Option<Url>,
    /// Navigation requests queued by script or anchor activation. Drained by
    /// the host with [`Document::take_navigation`].
    pending_navigation: Vec<NavigationRequest>,
    /// Per-control property state (dirty value/checked/selected), keyed by
    /// node id. Attribute changes do not clear these, matching the HTML
    /// property/attribute distinction for the supported subset.
    control_state: HashMap<NodeId, ControlState>,
}

impl Document {
    /// Parse HTML using the current tokenizer and a simple tree builder.
    ///
    /// The builder handles nested elements, void elements, comments, doctypes
    /// and mismatched closing tags by popping back to the nearest matching
    /// open element. Advanced HTML5 tree-construction modes are subsequent
    /// milestones.
    pub fn parse(input: &str) -> Result<Self, HtmlError> {
        let mut document = Document {
            nodes: vec![Node {
                kind: NodeKind::Document,
                children: Vec::new(),
                parent: None,
            }],
            root: 0,
            image_statuses: HashMap::new(),
            base_url: None,
            pending_navigation: Vec::new(),
            control_state: HashMap::new(),
        };
        let mut stack: Vec<NodeId> = vec![document.root];

        for token in tokenize(input)? {
            match token {
                Token::Doctype(name) => {
                    let id = document.push(NodeKind::Doctype(name));
                    document.append(document.root, id);
                }
                Token::Comment(text) => {
                    let id = document.push(NodeKind::Comment(text));
                    let parent = *stack.last().expect("document stack is never empty");
                    document.append(parent, id);
                }
                Token::Text(text) => {
                    let decoded = decode_entities(&text);
                    if !decoded.is_empty() {
                        let parent = *stack.last().expect("document stack is never empty");
                        document.push_text(parent, decoded);
                    }
                }
                Token::StartTag {
                    name,
                    attributes,
                    self_closing,
                } => {
                    let attributes = attributes
                        .into_iter()
                        .map(|attribute| Attribute {
                            name: attribute.name,
                            value: decode_entities(&attribute.value),
                        })
                        .collect();
                    let id = document.push(NodeKind::Element { name, attributes });
                    let parent = *stack.last().expect("document stack is never empty");
                    document.append(parent, id);
                    if !self_closing {
                        let is_void = matches!(
                            &document.nodes[id].kind,
                            NodeKind::Element { name, .. } if is_void_element(name)
                        );
                        if !is_void {
                            stack.push(id);
                        }
                    }
                }
                Token::EndTag(name) => {
                    if let Some(position) = stack.iter().rposition(|&node| {
                        matches!(
                            &document.nodes[node].kind,
                            NodeKind::Element { name: open_name, .. } if open_name == &name
                        )
                    }) {
                        if position > 0 {
                            stack.truncate(position);
                        }
                    }
                }
            }
        }

        Ok(document)
    }

    pub fn root(&self) -> NodeId {
        self.root
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id]
    }

    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    pub fn children(&self, id: NodeId) -> &[NodeId] {
        &self.nodes[id].children
    }

    /// Create a detached element node.
    pub fn create_element(&mut self, name: &str) -> NodeId {
        self.push(NodeKind::Element {
            name: name.to_ascii_lowercase(),
            attributes: Vec::new(),
        })
    }

    /// Create a detached text node.
    pub fn create_text(&mut self, text: &str) -> NodeId {
        self.push(NodeKind::Text(text.to_string()))
    }

    /// Append a child node, rejecting cycles.
    pub fn append_child(&mut self, parent: NodeId, child: NodeId) -> Result<(), String> {
        if parent == child || self.is_ancestor(child, parent) {
            return Err("cannot append a node to itself or its descendant".to_string());
        }
        if self.nodes[child].parent.is_some() {
            return Err("child already has a parent".to_string());
        }
        self.append(parent, child);
        Ok(())
    }

    /// Replace all children with a single text node (or no children for empty text).
    pub fn set_text_content(&mut self, node: NodeId, text: &str) {
        let children = std::mem::take(&mut self.nodes[node].children);
        for child in children {
            self.nodes[child].parent = None;
        }
        if !text.is_empty() {
            let child = self.create_text(text);
            self.append(node, child);
        }
    }

    /// Set or replace an element attribute.
    pub fn set_attribute(&mut self, node: NodeId, name: &str, value: &str) {
        // Changing an <img>'s `src` invalidates its cached resource; the new
        // reference is not fetched automatically (there is no live loader).
        // Layout falls back to alt text / a broken indicator.
        if name.eq_ignore_ascii_case("src")
            && matches!(&self.nodes[node].kind, NodeKind::Element { name, .. } if name == "img")
        {
            self.image_statuses.remove(&node);
        }
        if let NodeKind::Element { attributes, .. } = &mut self.nodes[node].kind {
            if let Some(attribute) = attributes
                .iter_mut()
                .find(|attribute| attribute.name.eq_ignore_ascii_case(name))
            {
                attribute.value = value.to_string();
            } else {
                attributes.push(Attribute {
                    name: name.to_ascii_lowercase(),
                    value: value.to_string(),
                });
            }
        }
    }

    /// Remove an attribute if present; returns whether it was removed.
    pub fn remove_attribute(&mut self, node: NodeId, name: &str) -> bool {
        if name.eq_ignore_ascii_case("src")
            && matches!(&self.nodes[node].kind, NodeKind::Element { name, .. } if name == "img")
        {
            self.image_statuses.remove(&node);
        }
        if let NodeKind::Element { attributes, .. } = &mut self.nodes[node].kind {
            let before = attributes.len();
            attributes.retain(|attribute| !attribute.name.eq_ignore_ascii_case(name));
            return before != attributes.len();
        }
        false
    }

    /// Whether an element carries the named attribute (HTML boolean attributes
    /// such as `checked`, `selected`, `disabled` and `multiple` are present
    /// even when their value text is empty).
    pub fn has_attribute(&self, node: NodeId, name: &str) -> bool {
        matches!(
            &self.nodes[node].kind,
            NodeKind::Element { attributes, .. }
                if attributes
                    .iter()
                    .any(|attribute| attribute.name.eq_ignore_ascii_case(name))
        )
    }

    /// Add or remove a boolean attribute (`disabled`, `checked`, `selected`).
    pub fn set_boolean_attribute(&mut self, node: NodeId, name: &str, present: bool) {
        if present {
            if !self.has_attribute(node, name) {
                self.set_attribute(node, name, "");
            }
        } else {
            self.remove_attribute(node, name);
        }
    }

    // ---- base URL, links and queued navigation ----

    /// The base URL used to resolve relative links, if known.
    pub fn base_url(&self) -> Option<&Url> {
        self.base_url.as_ref()
    }

    /// Set (or clear) the document's base URL. [`crate::page::PageLoader`]
    /// sets this from the final URL after redirects.
    pub fn set_base_url(&mut self, base_url: Option<Url>) {
        self.base_url = base_url;
    }

    /// Resolve a URL reference against this document's base URL.
    pub fn resolve_href(&self, href: &str) -> Result<String, LinkError> {
        resolve_link_target(self.base_url.as_ref(), href)
    }

    /// All `<a>` elements that carry an `href` attribute, in document order.
    pub fn link_elements(&self) -> Vec<NodeId> {
        self.nodes
            .iter()
            .enumerate()
            .filter_map(|(id, node)| match &node.kind {
                NodeKind::Element { name, attributes }
                    if name == "a"
                        && attributes.iter().any(|attribute| attribute.name == "href") =>
                {
                    Some(id)
                }
                _ => None,
            })
            .collect()
    }

    /// Collect every `<a href>` target resolved against the base URL, in
    /// document order. Anchors without an `href` are not links and are skipped.
    /// Unsupported schemes and missing bases are reported per link instead of
    /// being silently dropped or turned into relative paths.
    pub fn links(&self) -> Vec<Link> {
        self.link_elements()
            .into_iter()
            .filter_map(|node| {
                let href = self.attribute(node, "href")?.to_string();
                let resolved = self.resolve_href(&href);
                Some(Link {
                    node,
                    href,
                    resolved,
                })
            })
            .collect()
    }

    /// The value of an element's `href` property: the absolute HTTP(S) URL
    /// when it resolves, otherwise the raw attribute text. Returns `None` when
    /// the element has no `href` attribute.
    pub fn href_for(&self, node: NodeId) -> Option<String> {
        let href = self.attribute(node, "href")?;
        Some(self.resolve_href(href).unwrap_or_else(|_| href.to_string()))
    }

    /// Resolve `href` against the base URL and queue it as a navigation
    /// request for the host. The request is queued even when resolution fails
    /// (with the error recorded on the request) so the host can observe
    /// unsupported schemes; the returned result reports the outcome.
    pub fn queue_navigation(&mut self, href: &str) -> Result<String, LinkError> {
        let resolved = self.resolve_href(href);
        self.pending_navigation.push(NavigationRequest {
            href: href.trim().to_string(),
            resolved: resolved.clone(),
        });
        resolved
    }

    /// Remove and return the oldest queued navigation request.
    pub fn take_navigation(&mut self) -> Option<NavigationRequest> {
        if self.pending_navigation.is_empty() {
            None
        } else {
            Some(self.pending_navigation.remove(0))
        }
    }

    /// All navigation requests queued so far, in order.
    pub fn pending_navigation(&self) -> &[NavigationRequest] {
        &self.pending_navigation
    }

    // ---- form controls ----

    /// The effective `type` of an `<input>`: the lowercased `type` attribute,
    /// defaulting to `"text"` when absent or empty. Returns `None` for
    /// non-input elements.
    pub fn input_type(&self, node: NodeId) -> Option<String> {
        if self.element_name(node) != Some("input") {
            return None;
        }
        let raw = self.attribute(node, "type").unwrap_or("").trim();
        Some(if raw.is_empty() {
            "text".to_string()
        } else {
            raw.to_ascii_lowercase()
        })
    }

    /// The DOM `type` property of form controls: `<input>` type (default
    /// `text`), `<button>` type (default `submit`), `<select>` type
    /// (`select-one`/`select-multiple`) and `<textarea>` (`textarea`).
    pub fn control_type(&self, node: NodeId) -> Option<String> {
        match self.element_name(node)? {
            "input" => self.input_type(node),
            "button" => {
                let raw = self.attribute(node, "type").unwrap_or("").trim();
                Some(if raw.is_empty() {
                    "submit".to_string()
                } else {
                    raw.to_ascii_lowercase()
                })
            }
            "select" => Some(if self.has_attribute(node, "multiple") {
                "select-multiple".to_string()
            } else {
                "select-one".to_string()
            }),
            "textarea" => Some("textarea".to_string()),
            _ => None,
        }
    }

    /// Whether a node is a form-associated control element.
    pub fn is_form_control(&self, node: NodeId) -> bool {
        matches!(
            self.element_name(node),
            Some("input" | "button" | "select" | "textarea" | "option" | "fieldset")
        )
    }

    /// Whether an `<input>` is a checkbox or radio button.
    pub fn is_checkable_input(&self, node: NodeId) -> bool {
        matches!(self.input_type(node).as_deref(), Some("checkbox" | "radio"))
    }

    /// The current `value` property of a form control, if the node has one.
    ///
    /// - text-like `<input>`: dirty value, else the `value` attribute, else `""`
    /// - checkbox/radio: the `value` attribute, else `"on"`
    /// - submit/reset/button inputs: the `value` attribute, else `""`
    /// - `<textarea>`: its text content (the engine keeps value and text in sync)
    /// - `<select>`: the selected option's value, else `""`
    /// - `<option>`: the `value` attribute, else trimmed text content
    /// - `<button>`: the `value` attribute, else `""`
    pub fn control_value(&self, node: NodeId) -> Option<String> {
        match self.element_name(node)? {
            "input" => {
                let input_type = self.input_type(node).unwrap_or_default();
                let value = match input_type.as_str() {
                    "checkbox" | "radio" => self
                        .attribute(node, "value")
                        .map(str::to_string)
                        .unwrap_or_else(|| "on".to_string()),
                    "submit" | "reset" | "button" | "image" => {
                        self.attribute(node, "value").unwrap_or("").to_string()
                    }
                    _ => self
                        .control_state
                        .get(&node)
                        .and_then(|state| state.value.clone())
                        .or_else(|| self.attribute(node, "value").map(str::to_string))
                        .unwrap_or_default(),
                };
                Some(value)
            }
            "textarea" => Some(self.text_content(node)),
            "select" => {
                let index = self.selected_index(node);
                if index < 0 {
                    return Some(String::new());
                }
                let options = self.option_nodes(node);
                Some(
                    options
                        .get(index as usize)
                        .map(|&option| self.option_value(option))
                        .unwrap_or_default(),
                )
            }
            "option" => Some(self.option_value(node)),
            "button" => Some(self.attribute(node, "value").unwrap_or("").to_string()),
            _ => None,
        }
    }

    /// Set a control's `value` property.
    ///
    /// Checkboxes, radios and buttons use the `value` attribute (as in HTML);
    /// text-like inputs keep a dirty value separate from the attribute;
    /// textareas update their text content; selects select the option whose
    /// value matches (or clear the selection when nothing matches).
    pub fn set_control_value(&mut self, node: NodeId, value: &str) {
        match self.element_name(node) {
            Some("input") => match self.input_type(node).unwrap_or_default().as_str() {
                "checkbox" | "radio" | "submit" | "reset" | "button" | "image" => {
                    self.set_attribute(node, "value", value);
                }
                _ => {
                    self.control_state.entry(node).or_default().value = Some(value.to_string());
                }
            },
            Some("textarea") => {
                self.set_text_content(node, value);
            }
            Some("select") => {
                let options = self.option_nodes(node);
                self.materialize_selection(node);
                let mut matched = None;
                for (index, &option) in options.iter().enumerate() {
                    if matched.is_none() && self.option_value(option) == value {
                        matched = Some(index);
                    }
                }
                for (index, &option) in options.iter().enumerate() {
                    self.control_state.entry(option).or_default().selected =
                        Some(Some(index) == matched);
                }
            }
            Some("option") => {
                self.set_attribute(node, "value", value);
            }
            Some("button") => {
                self.set_attribute(node, "value", value);
            }
            _ => {}
        }
    }

    /// The checkedness of a checkbox/radio input, or `None` for other nodes.
    pub fn input_checked(&self, node: NodeId) -> Option<bool> {
        if !self.is_checkable_input(node) {
            return None;
        }
        if let Some(checked) = self
            .control_state
            .get(&node)
            .and_then(|state| state.checked)
        {
            return Some(checked);
        }
        Some(self.has_attribute(node, "checked"))
    }

    /// Set a checkbox/radio's `checked` property. Checking a radio button
    /// unchecks the other radios in the same group: same `name`, same nearest
    /// ancestor `<form>` and same document.
    pub fn set_input_checked(&mut self, node: NodeId, checked: bool) {
        if !self.is_checkable_input(node) {
            return;
        }
        self.control_state.entry(node).or_default().checked = Some(checked);
        if checked && self.input_type(node).as_deref() == Some("radio") {
            let name = self.attribute(node, "name").unwrap_or("").to_string();
            let form = self.nearest_ancestor(node, "form");
            let mut others = Vec::new();
            for (id, candidate) in self.nodes.iter().enumerate() {
                if id == node || self.input_type(id).as_deref() != Some("radio") {
                    continue;
                }
                if candidate.parent.is_none() && !self.is_attached(id) {
                    continue;
                }
                if self.attribute(id, "name").unwrap_or("") != name {
                    continue;
                }
                if self.nearest_ancestor(id, "form") == form {
                    others.push(id);
                }
            }
            for other in others {
                self.control_state.entry(other).or_default().checked = Some(false);
            }
        }
    }

    /// All `<option>` descendants of a `<select>` (including inside
    /// `<optgroup>`), in document order.
    pub fn option_nodes(&self, select: NodeId) -> Vec<NodeId> {
        let mut options = Vec::new();
        self.collect_options(select, &mut options);
        options
    }

    fn collect_options(&self, node: NodeId, options: &mut Vec<NodeId>) {
        for &child in self.children(node) {
            match &self.nodes[child].kind {
                NodeKind::Element { name, .. } if name == "option" => options.push(child),
                NodeKind::Element { name, .. } if name == "optgroup" => {
                    self.collect_options(child, options)
                }
                _ => {}
            }
        }
    }

    /// The effective value of an `<option>`: its `value` attribute when
    /// present, otherwise its trimmed text content.
    pub fn option_value(&self, option: NodeId) -> String {
        self.attribute(option, "value")
            .map(str::to_string)
            .unwrap_or_else(|| self.text_content(option).trim().to_string())
    }

    /// The selected index of a `<select>`, or `-1` when nothing is selected.
    /// A single-select without any selectedness defaults to its first option.
    pub fn selected_index(&self, select: NodeId) -> i32 {
        if self.element_name(select) != Some("select") {
            return -1;
        }
        let options = self.option_nodes(select);
        let multiple = self.has_attribute(select, "multiple");
        let mut any_dirty = false;
        let mut selected_attr = None;
        for (index, &option) in options.iter().enumerate() {
            let dirty = self
                .control_state
                .get(&option)
                .and_then(|state| state.selected);
            if let Some(selected) = dirty {
                any_dirty = true;
                if selected {
                    return index as i32;
                }
            } else if selected_attr.is_none() && self.has_attribute(option, "selected") {
                selected_attr = Some(index as i32);
            }
        }
        if let Some(index) = selected_attr {
            return index;
        }
        if any_dirty {
            return -1;
        }
        if multiple || options.is_empty() {
            return -1;
        }
        0
    }

    /// Set a `<select>`'s selected index. `-1` (or any out-of-range index)
    /// clears the selection. For single-selects exactly this option becomes
    /// selected; for multiple-selects all other options are deselected, which
    /// matches the DOM `selectedIndex` setter.
    pub fn set_selected_index(&mut self, select: NodeId, index: i32) {
        if self.element_name(select) != Some("select") {
            return;
        }
        let options = self.option_nodes(select);
        self.materialize_selection(select);
        for (position, &option) in options.iter().enumerate() {
            let selected = index >= 0 && position as i32 == index;
            self.control_state.entry(option).or_default().selected = Some(selected);
        }
    }

    /// An `<option>`'s `selected` property. Options without dirty state derive
    /// selectedness from the `selected` attribute and, for single-selects, the
    /// default first-option selection.
    pub fn option_selected(&self, option: NodeId) -> Option<bool> {
        if self.element_name(option) != Some("option") {
            return None;
        }
        if let Some(selected) = self
            .control_state
            .get(&option)
            .and_then(|state| state.selected)
        {
            return Some(selected);
        }
        if self.has_attribute(option, "selected") {
            return Some(true);
        }
        if let Some(select) = self.nearest_ancestor(option, "select") {
            let options = self.option_nodes(select);
            if let Some(position) = options.iter().position(|&candidate| candidate == option) {
                return Some(self.selected_index(select) == position as i32);
            }
        }
        Some(false)
    }

    /// Set an `<option>`'s `selected` property. Inside a single-select this
    /// deselects sibling options; inside a multiple-select it only changes
    /// this option.
    pub fn set_option_selected(&mut self, option: NodeId, selected: bool) {
        if self.element_name(option) != Some("option") {
            return;
        }
        if let Some(select) = self.nearest_ancestor(option, "select") {
            self.materialize_selection(select);
            if selected && !self.has_attribute(select, "multiple") {
                let options = self.option_nodes(select);
                for other in options {
                    if other != option {
                        self.control_state.entry(other).or_default().selected = Some(false);
                    }
                }
            }
        }
        self.control_state.entry(option).or_default().selected = Some(selected);
    }

    /// Materialize the currently selected option into explicit dirty states so
    /// later property changes start from a stable selection.
    fn materialize_selection(&mut self, select: NodeId) {
        let options = self.option_nodes(select);
        let current = self.selected_index(select);
        for (position, &option) in options.iter().enumerate() {
            self.control_state.entry(option).or_default().selected =
                Some(current == position as i32);
        }
    }

    /// The nearest ancestor element with the given tag name.
    pub fn nearest_ancestor(&self, node: NodeId, tag: &str) -> Option<NodeId> {
        let mut current = self.parent(node);
        while let Some(id) = current {
            if self.element_name(id) == Some(tag) {
                return Some(id);
            }
            current = self.parent(id);
        }
        None
    }

    fn is_attached(&self, node: NodeId) -> bool {
        let mut current = Some(node);
        while let Some(id) = current {
            if id == self.root {
                return true;
            }
            current = self.parent(id);
        }
        false
    }

    /// Descendant form controls (`input`, `button`, `select`, `textarea`) of a
    /// node in document order.
    pub fn form_controls(&self, node: NodeId) -> Vec<NodeId> {
        let mut controls = Vec::new();
        self.collect_controls(node, &mut controls);
        controls
    }

    fn collect_controls(&self, node: NodeId, controls: &mut Vec<NodeId>) {
        for &child in self.children(node) {
            if matches!(
                self.element_name(child),
                Some("input" | "button" | "select" | "textarea")
            ) {
                controls.push(child);
            }
            if matches!(self.element_name(child), Some("select" | "textarea")) {
                continue;
            }
            self.collect_controls(child, controls);
        }
    }

    /// Collect the form data of a `<form>` (or any subtree, e.g. the document
    /// root) as success-control name/value pairs, in document order. Disabled
    /// controls, unnamed controls, unchecked checkboxes/radios, submit/reset/
    /// button controls and file inputs are skipped. No network submission is
    /// performed.
    pub fn form_entries(&self, form: NodeId) -> Vec<(String, String)> {
        let mut entries = Vec::new();
        self.collect_form_entries(form, &mut entries);
        entries
    }

    /// Form entries for every control in the document that has a non-empty
    /// `name`, in document order.
    pub fn all_form_entries(&self) -> Vec<(String, String)> {
        self.form_entries(self.root)
    }

    fn collect_form_entries(&self, node: NodeId, entries: &mut Vec<(String, String)>) {
        for &child in self.children(node) {
            let Some(tag) = self.element_name(child) else {
                self.collect_form_entries(child, entries);
                continue;
            };
            match tag {
                "input" | "select" | "textarea" => {
                    if let Some(entry) = self.successful_control(child) {
                        entries.push(entry);
                    }
                    if tag == "select" || tag == "textarea" {
                        continue;
                    }
                    self.collect_form_entries(child, entries);
                }
                "button" => {}
                _ => self.collect_form_entries(child, entries),
            }
        }
    }

    fn successful_control(&self, node: NodeId) -> Option<(String, String)> {
        let name = self.attribute(node, "name")?;
        if name.is_empty() || self.has_attribute(node, "disabled") {
            return None;
        }
        match self.element_name(node)? {
            "input" => {
                let input_type = self.input_type(node).unwrap_or_default();
                if matches!(
                    input_type.as_str(),
                    "submit" | "reset" | "button" | "image" | "file"
                ) {
                    return None;
                }
                if self.is_checkable_input(node) && !self.input_checked(node).unwrap_or(false) {
                    return None;
                }
                Some((
                    name.to_string(),
                    self.control_value(node).unwrap_or_default(),
                ))
            }
            "select" => {
                if self.selected_index(node) < 0 {
                    return None;
                }
                Some((
                    name.to_string(),
                    self.control_value(node).unwrap_or_default(),
                ))
            }
            "textarea" => Some((
                name.to_string(),
                self.control_value(node).unwrap_or_default(),
            )),
            _ => None,
        }
    }

    /// Run a control's default activation behaviour after a non-cancelled
    /// `click` event. Checkboxes toggle, unchecked radios become checked (and
    /// uncheck their group), clicking an `<a href>` queues a navigation
    /// request, and `<option>` clicks select the option. Returns `true` when
    /// the control's value/checked state changed (the host then dispatches
    /// `input` and `change`); anchor navigation does not.
    pub fn activation_behavior(&mut self, node: NodeId) -> bool {
        match self.element_name(node) {
            Some("input") => match self.input_type(node).unwrap_or_default().as_str() {
                "checkbox" => {
                    let checked = self.input_checked(node).unwrap_or(false);
                    self.set_input_checked(node, !checked);
                    true
                }
                "radio" => {
                    if self.input_checked(node).unwrap_or(false) {
                        false
                    } else {
                        self.set_input_checked(node, true);
                        true
                    }
                }
                _ => false,
            },
            Some("a") | Some("area") => {
                if let Some(href) = self.attribute(node, "href").map(str::to_string) {
                    let _ = self.queue_navigation(&href);
                }
                false
            }
            Some("option") => {
                self.set_option_selected(node, true);
                false
            }
            _ => false,
        }
    }

    pub fn find_by_id(&self, id: &str) -> Option<NodeId> {
        self.nodes.iter().position(|node| {
            matches!(
                &node.kind,
                NodeKind::Element { attributes, .. }
                    if attributes
                        .iter()
                        .any(|attribute| attribute.name == "id" && attribute.value == id)
            )
        })
    }

    /// Serialize the children of a node as HTML.
    pub fn inner_html(&self, node: NodeId) -> String {
        let mut output = String::new();
        for &child in self.children(node) {
            self.write_node(child, &mut output);
        }
        output
    }

    /// Replace a node's children with a parsed HTML fragment.
    pub fn set_inner_html(&mut self, node: NodeId, html: &str) -> Result<(), String> {
        let parsed = Document::parse(html).map_err(|error| error.to_string())?;
        let children = parsed.children(parsed.root()).to_vec();
        self.clear_children(node);
        for child in children {
            let clone = self.clone_subtree(&parsed, child);
            self.append(node, clone);
        }
        Ok(())
    }

    fn clear_children(&mut self, node: NodeId) {
        let children = std::mem::take(&mut self.nodes[node].children);
        for child in children {
            self.nodes[child].parent = None;
        }
    }

    fn clone_subtree(&mut self, source: &Document, source_id: NodeId) -> NodeId {
        let kind = source.nodes[source_id].kind.clone();
        let new_id = self.push(kind);
        for &child in source.children(source_id) {
            let cloned = self.clone_subtree(source, child);
            self.append(new_id, cloned);
        }
        new_id
    }

    fn write_node(&self, node: NodeId, output: &mut String) {
        match &self.nodes[node].kind {
            NodeKind::Document => {
                for &child in &self.nodes[node].children {
                    self.write_node(child, output);
                }
            }
            NodeKind::Doctype(name) => {
                output.push_str("<!DOCTYPE ");
                output.push_str(name);
                output.push('>');
            }
            NodeKind::Comment(text) => {
                output.push_str("<!--");
                output.push_str(text);
                output.push_str("-->");
            }
            NodeKind::Text(text) => escape_html(text, output),
            NodeKind::Element { name, attributes } => {
                output.push('<');
                output.push_str(name);
                for attribute in attributes {
                    output.push(' ');
                    output.push_str(&attribute.name);
                    output.push_str("=\"");
                    escape_attribute(&attribute.value, output);
                    output.push('"');
                }
                output.push('>');
                if !is_void_element(name) {
                    for &child in &self.nodes[node].children {
                        self.write_node(child, output);
                    }
                    output.push_str("</");
                    output.push_str(name);
                    output.push('>');
                }
            }
        }
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].parent
    }

    pub fn element_name(&self, id: NodeId) -> Option<&str> {
        match &self.nodes[id].kind {
            NodeKind::Element { name, .. } => Some(name),
            _ => None,
        }
    }

    /// The recorded load status of an `<img>` element, if it was processed by
    /// a [`crate::page::PageLoader`].
    ///
    /// `None` means the image was never requested (for example the document
    /// was parsed directly with [`Document::parse`]). Layout and paint treat
    /// a missing status like a broken image: alt text or a broken indicator
    /// is drawn instead of pixels.
    pub fn image(&self, node: NodeId) -> Option<&ImageStatus> {
        self.image_statuses.get(&node)
    }

    /// Record (or replace) the load status of an `<img>` element.
    pub fn set_image(&mut self, node: NodeId, status: ImageStatus) {
        self.image_statuses.insert(node, status);
    }

    /// Remove any recorded status for a node.
    pub fn clear_image(&mut self, node: NodeId) {
        self.image_statuses.remove(&node);
    }

    /// All `<img>` element ids in document order.
    pub fn image_elements(&self) -> Vec<NodeId> {
        self.nodes
            .iter()
            .enumerate()
            .filter_map(|(id, node)| match &node.kind {
                NodeKind::Element { name, .. } if name == "img" => Some(id),
                _ => None,
            })
            .collect()
    }

    pub fn attribute(&self, id: NodeId, name: &str) -> Option<&str> {
        match &self.nodes[id].kind {
            NodeKind::Element { attributes, .. } => attributes
                .iter()
                .find(|attribute| attribute.name == name)
                .map(|attribute| attribute.value.as_str()),
            _ => None,
        }
    }

    /// Find the first element with the given ASCII-lowercase name.
    pub fn find_first(&self, name: &str) -> Option<NodeId> {
        self.nodes.iter().position(
            |node| matches!(&node.kind, NodeKind::Element { name: tag, .. } if tag == name),
        )
    }

    /// Concatenate descendant text nodes in document order.
    pub fn text_content(&self, id: NodeId) -> String {
        let mut out = String::new();
        self.collect_text(id, &mut out);
        out
    }

    fn collect_text(&self, id: NodeId, out: &mut String) {
        if let NodeKind::Text(text) = &self.nodes[id].kind {
            out.push_str(text);
        }
        for child in &self.nodes[id].children {
            self.collect_text(*child, out);
        }
    }

    fn push(&mut self, kind: NodeKind) -> NodeId {
        let id = self.nodes.len();
        self.nodes.push(Node {
            kind,
            children: Vec::new(),
            parent: None,
        });
        id
    }

    fn append(&mut self, parent: NodeId, child: NodeId) {
        self.nodes[parent].children.push(child);
        self.nodes[child].parent = Some(parent);
    }

    fn is_ancestor(&self, candidate: NodeId, node: NodeId) -> bool {
        let mut current = Some(node);
        while let Some(id) = current {
            if id == candidate {
                return true;
            }
            current = self.nodes[id].parent;
        }
        false
    }

    fn push_text(&mut self, parent: NodeId, text: String) {
        if let Some(last) = self.nodes[parent].children.last().copied() {
            if let NodeKind::Text(existing) = &mut self.nodes[last].kind {
                existing.push_str(&text);
                return;
            }
        }
        let id = self.push(NodeKind::Text(text));
        self.append(parent, id);
    }
}

fn is_void_element(name: &str) -> bool {
    matches!(
        name,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

fn escape_html(text: &str, output: &mut String) {
    for ch in text.chars() {
        match ch {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            other => output.push(other),
        }
    }
}

fn escape_attribute(text: &str, output: &mut String) {
    for ch in text.chars() {
        match ch {
            '&' => output.push_str("&amp;"),
            '"' => output.push_str("&quot;"),
            '<' => output.push_str("&lt;"),
            other => output.push(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_nested_elements_and_void_elements() {
        let document =
            Document::parse("<div><p>Hello <b>world</b></p><br><img src=\"x\"></div>").unwrap();
        let div = document.find_first("div").unwrap();
        let p = document.find_first("p").unwrap();
        let b = document.find_first("b").unwrap();
        assert_eq!(document.children(div)[0], p);
        assert_eq!(document.text_content(p), "Hello world");
        assert_eq!(document.children(p)[1], b);
        assert!(document.find_first("br").is_some());
        let img = document.find_first("img").unwrap();
        assert!(matches!(
            &document.node(img).kind,
            NodeKind::Element { attributes, .. } if attributes[0].value == "x"
        ));
    }

    #[test]
    fn decodes_text_and_attribute_entities() {
        let document = Document::parse("<p title=\"a &amp; b\">&lt;&#65;&#x42;&gt;</p>").unwrap();
        let p = document.find_first("p").unwrap();
        assert_eq!(document.text_content(p), "<AB>");
        assert!(matches!(
            &document.node(p).kind,
            NodeKind::Element { attributes, .. } if attributes[0].value == "a & b"
        ));
    }

    #[test]
    fn mismatch_closing_tag_pops_to_nearest_match() {
        let document = Document::parse("<div><span>text</div><p>after</p>").unwrap();
        let root_text = document.text_content(document.root());
        assert!(root_text.contains("textafter"));
        let tags: Vec<&str> = document
            .nodes()
            .iter()
            .filter_map(|node| match &node.kind {
                NodeKind::Element { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(tags, vec!["div", "span", "p"]);
    }

    #[test]
    fn links_resolve_relative_absolute_protocol_relative_and_fragment_targets() {
        let mut document = Document::parse(
            "<body>\
             <a href=\"docs/page.html\">Docs</a>\
             <a href=\"https://example.org/x?y=1#z\">Abs</a>\
             <a href=\"//cdn.example/a\">Proto</a>\
             <a href=\"#section\">Hash</a>\
             <a href=\"mailto:ada@example.com\">Mail</a>\
             <a href=\"javascript:void(0)\">JS</a>\
             <a>No href</a>\
             <a href=\"\">Empty</a>\
             </body>",
        )
        .unwrap();
        // Without a base, relative targets are unresolved but absolute ones work.
        assert_eq!(document.links()[0].resolved, Err(LinkError::MissingBase));
        assert_eq!(
            document.links()[1].url(),
            Some("https://example.org/x?y=1#z")
        );

        document.set_base_url(Some(
            Url::parse("https://example.com/dir/index.html?q=1#old").unwrap(),
        ));
        let links = document.links();
        assert_eq!(links.len(), 7, "anchors without href are not links");
        assert_eq!(links[0].href, "docs/page.html");
        assert_eq!(
            links[0].url(),
            Some("https://example.com/dir/docs/page.html")
        );
        assert_eq!(links[1].url(), Some("https://example.org/x?y=1#z"));
        assert_eq!(links[2].url(), Some("https://cdn.example/a"));
        assert_eq!(
            links[3].url(),
            Some("https://example.com/dir/index.html?q=1#section")
        );
        assert_eq!(
            links[4].resolved,
            Err(LinkError::UnsupportedScheme("mailto".to_string()))
        );
        assert_eq!(
            links[5].resolved,
            Err(LinkError::UnsupportedScheme("javascript".to_string()))
        );
        // An empty href resolves to the base URL with its fragment removed.
        assert_eq!(
            links[6].url(),
            Some("https://example.com/dir/index.html?q=1")
        );
        assert_eq!(
            document.base_url().map(Url::as_string).as_deref(),
            Some("https://example.com/dir/index.html?q=1#old")
        );
        let anchor = document.find_first("a").unwrap();
        assert_eq!(
            document.href_for(anchor).as_deref(),
            Some("https://example.com/dir/docs/page.html")
        );
    }

    #[test]
    fn unresolved_links_report_errors_and_href_property_falls_back_to_the_raw_value() {
        let document = Document::parse(
            "<body><a href=\"next.html\">Next</a><a href=\"mailto:a@b\">Mail</a>\
             <a href=\"https://ok.example/x\">Ok</a></body>",
        )
        .unwrap();
        let links = document.links();
        assert_eq!(links[0].resolved, Err(LinkError::MissingBase));
        assert_eq!(
            links[1].resolved,
            Err(LinkError::UnsupportedScheme("mailto".to_string()))
        );
        assert_eq!(links[2].url(), Some("https://ok.example/x"));
        // The DOM href property keeps the raw text when it cannot resolve.
        assert_eq!(
            document.href_for(links[0].node).as_deref(),
            Some("next.html")
        );
        assert_eq!(
            document.href_for(links[1].node).as_deref(),
            Some("mailto:a@b")
        );
        // Unsupported schemes are rejected even with a base.
        let base = Url::parse("https://example.com/").unwrap();
        assert_eq!(
            resolve_link(Some(&base), "ftp://example.com/file"),
            Err(LinkError::UnsupportedScheme("ftp".to_string()))
        );
        assert_eq!(
            resolve_link(Some(&base), "data:text/html,hi"),
            Err(LinkError::UnsupportedScheme("data".to_string()))
        );
        // Malformed absolute HTTP URLs surface the URL parser's error.
        assert!(matches!(
            resolve_link(Some(&base), "http://[::1/"),
            Err(LinkError::InvalidUrl(UrlError::UnclosedIpv6))
        ));
        assert!(LinkError::MissingBase.to_string().contains("base URL"));
    }

    #[test]
    fn queued_navigation_records_resolved_and_failed_targets_in_order() {
        let mut document = Document::parse("<body></body>").unwrap();
        document.set_base_url(Some(Url::parse("https://example.com/a/b").unwrap()));
        assert_eq!(
            document.queue_navigation("c?x=1").unwrap(),
            "https://example.com/a/c?x=1"
        );
        assert_eq!(
            document.queue_navigation("mailto:ada@example.com"),
            Err(LinkError::UnsupportedScheme("mailto".to_string()))
        );
        let pending = document.pending_navigation().to_vec();
        assert_eq!(pending.len(), 2);
        assert_eq!(pending[0].href, "c?x=1");
        assert_eq!(pending[0].url(), Some("https://example.com/a/c?x=1"));
        assert_eq!(pending[1].href, "mailto:ada@example.com");
        assert_eq!(
            pending[1].resolved,
            Err(LinkError::UnsupportedScheme("mailto".to_string()))
        );
        assert_eq!(document.take_navigation().unwrap().href, "c?x=1");
        assert_eq!(
            document.take_navigation().unwrap().href,
            "mailto:ada@example.com"
        );
        assert!(document.take_navigation().is_none());
    }

    #[test]
    fn select_state_handles_default_single_and_multiple_selection() {
        let mut document = Document::parse(
            "<body>\
             <select id=\"single\"><option value=\"a\">A</option><option value=\"b\">B</option></select>\
             <select id=\"multi\" multiple><option value=\"x\">X</option><option value=\"y\" selected>Y</option></select>\
             </body>",
        )
        .unwrap();
        let single = document.find_by_id("single").unwrap();
        let multi = document.find_by_id("multi").unwrap();
        // A single-select with no selected attribute defaults to its first option.
        assert_eq!(document.selected_index(single), 0);
        assert_eq!(document.control_value(single).as_deref(), Some("a"));
        // A multiple-select does not auto-select its first option.
        assert_eq!(document.selected_index(multi), 1);
        assert_eq!(document.control_value(multi).as_deref(), Some("y"));

        let multi_options = document.option_nodes(multi);
        document.set_option_selected(multi_options[0], true);
        assert_eq!(document.selected_index(multi), 0);
        assert_eq!(document.option_selected(multi_options[1]), Some(true));
        assert_eq!(document.selected_index(multi), 0);

        document.set_selected_index(single, 1);
        assert_eq!(document.control_value(single).as_deref(), Some("b"));
        let single_options = document.option_nodes(single);
        assert_eq!(document.option_selected(single_options[0]), Some(false));
        document.set_selected_index(single, -1);
        assert_eq!(document.selected_index(single), -1);
        assert_eq!(document.control_value(single).as_deref(), Some(""));
    }
}
