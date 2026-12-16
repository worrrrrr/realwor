//! `realwor-web` — the Realwor desktop browser engine.
//!
//! The engine is written from scratch in pure Rust. No Servo, Blitz, WebKit,
//! Chromium, Gecko, Electron, Tauri, or system webview is used.
//!
//! Current foundation:
//! - [`html`]: HTML tokenizer and entity decoding
//! - [`dom`]: document tree and initial tree builder
//! - [`css`]: stylesheet parser and selector matcher
//! - [`style`]: cascade and computed-style foundation
//! - [`layout`]: block/inline layout and CSS box model foundation
//! - [`paint`]: style-to-display-list conversion
//! - [`render`]: headless software rasterizer and PNG snapshots
//! - [`font`]: pure-Rust text shaping (rustybuzz via `cosmic-text`) and
//!   anti-aliased vector glyph rasterization (swash), with fontdb discovery
//!   and a `font8x8` bitmap fallback for missing glyphs or missing fonts
//! - [`image`]: PNG decoding and per-`<img>` load status
//! - [`js`]: JavaScript lexer, AST, parser, tree-walking interpreter,
//!   `Promise`/microtasks and `fetch`
//! - [`url`]: URL parsing
//! - [`net`]: HTTP/1.1 client and response parsing (HTTP and HTTPS/TLS), plus
//!   the browser-style [`net::Client`] (redirects, cookies, gzip/deflate)
//! - [`cookies`]: RFC 6265-style cookie jar used by [`net::Client`]
//! - [`page`]: HTML + external stylesheet/script/image resource loading
//!
//! Text shaping and vector fonts are opt-in through [`font::FontContext`],
//! [`LayoutEngine::layout_with_fonts`], [`DisplayList::build_with_fonts`] and
//! [`DisplayItem::ShapedText`]; the original placeholder metrics and bitmap
//! renderer remain the defaults for API compatibility. See the `font` module
//! docs and `examples/text_demo.rs`. GPU rendering, browser UI and browser
//! control are subsequent milestones.

#![forbid(unsafe_code)]

pub mod browser;
pub mod color;
pub mod cookies;
pub mod css;
pub mod dom;
pub mod font;
pub mod html;
pub mod image;
pub mod js;
pub mod layout;
pub mod net;
pub mod page;
pub mod paint;
pub mod render;
pub mod style;
#[cfg(test)]
mod test_support;
pub mod url;

pub use browser::{BrowserRuntime, DomHandle};
pub use color::Color;
pub use cookies::{parse_cookie_date, Cookie, CookieJar};
pub use css::{
    parse_declarations, parse_inline_style, Combinator, CompoundSelector, Declaration, Selector,
    StyleRule, Stylesheet,
};
pub use dom::{
    resolve_link, resolve_link_target, Document, Link, LinkError, NavigationRequest, Node, NodeId,
    NodeKind,
};
pub use font::{FontContext, FontError, GlyphRaster, ShapedGlyph, ShapedText, TextStyle};
pub use html::{decode_entities, tokenize, Attribute, HtmlError, Token, Tokenizer};
pub use image::{
    decode_png, decode_png_with_pixel_limit, ImageError, ImageFailure, ImageResource, ImageStatus,
    DEFAULT_MAX_IMAGE_BYTES, DEFAULT_MAX_IMAGE_PIXELS,
};
pub use layout::{BoxKind, ControlKind, Edges, LayoutBox, LayoutEngine, LayoutResult, Rect, Size};
pub use net::{
    decode_content_encoding, fetch_url, fetch_url_with_trust, fetch_url_with_trust_limited,
    http_get, parse_response, send_with_trust, Client, ClientResponse, HttpError, HttpRequest,
    HttpResponse, TrustStore, DEFAULT_MAX_REDIRECTS,
};
pub use page::{LoadedPage, PageError, PageLoader};
pub use paint::{DisplayItem, DisplayList};
pub use render::{Frame, SoftwareRenderer};
pub use style::{ComputedStyle, StyleResolver};
pub use url::{Url, UrlError};
