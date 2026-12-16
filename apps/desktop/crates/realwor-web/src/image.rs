//! Image resources: PNG decoding and per-`<img>` load status.
//!
//! This milestone adds real image support to the pure-Rust engine:
//!
//! - [`decode_png`] decodes PNG bytes into tightly packed, straight-alpha RGBA8
//!   pixels using the pure-Rust `png` crate (already a dependency, also used
//!   for snapshots). It expands paletted/1-2-4-bit grayscale images, strips
//!   16-bit samples to 8 bits and expands `tRNS` transparency into alpha.
//! - [`ImageStatus`] records the result of loading one `<img>` element:
//!   [`ImageStatus::Loaded`] holding an [`ImageResource`], or
//!   [`ImageStatus::Failed`] with the URL and a human-readable reason. Load
//!   failures are data, never fatal page errors.
//! - [`ImageResource`] is the decoded, immutable pixel buffer carried from
//!   layout to paint to the software rasterizer. Resources are shared through
//!   `Arc` so cloning a [`crate::dom::Document`] or a display list does not
//!   copy pixels.
//!
//! The loader stores these statuses on the [`crate::dom::Document`] (see
//! `Document::image` / `Document::set_image`) keyed by the `<img>` node id.
//! That keeps the existing pipeline APIs (`LayoutEngine::layout`,
//! `DisplayList::build`, `SoftwareRenderer::render`) unchanged while letting
//! images flow end-to-end, including through `realwor-ui`.
//!
//! Format support is intentionally PNG-only. Other formats (JPEG, GIF, WebP,
//! SVG, BMP, ...) are rejected with an error and reported as broken images.
//! Adding the `image` crate would widen format support but costs a new
//! dependency and lockfile change; `png` is already compiled for snapshots.
//! Animated PNGs render their first frame. ICC profiles, gamma correction,
//! EXIF orientation and color management are not applied.
//!
//! Current scope and limitations:
//!
//! - Only `<img src>` is loaded. CSS `background-image`, `srcset`/`<picture>`,
//!   `data:` URLs and lazy loading are not implemented.
//! - Images are fetched by [`crate::page::PageLoader`] before page scripts
//!   run, so an `<img>` created or re-pointed by JavaScript is not fetched
//!   (it renders as the broken-image fallback). Each `<img>` is fetched
//!   independently; there is no cross-image cache.
//! - Rasterization scales with nearest-neighbor sampling and no image
//!   smoothing or `object-fit`; layout ignores `min`/`max` sizes and `float`.

use std::fmt;
use std::sync::Arc;

use crate::color::Color;

/// Default upper bound on the encoded bytes accepted for one image resource.
pub const DEFAULT_MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;

/// Default upper bound on decoded pixels (16 megapixels -> at most 64 MiB RGBA).
pub const DEFAULT_MAX_IMAGE_PIXELS: u64 = 16 * 1024 * 1024;

/// Why an image could not be decoded into RGBA pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageError {
    /// The input was empty, truncated, or not a PNG stream.
    InvalidData(String),
    /// The PNG decoded to a form this engine does not support.
    Unsupported(String),
    /// The image dimensions exceed the configured pixel limit.
    TooLarge {
        width: u32,
        height: u32,
        max_pixels: u64,
    },
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidData(message) => write!(f, "invalid image data: {message}"),
            Self::Unsupported(message) => write!(f, "unsupported image: {message}"),
            Self::TooLarge {
                width,
                height,
                max_pixels,
            } => write!(
                f,
                "image is {width}x{height} pixels, over the {max_pixels}-pixel limit"
            ),
        }
    }
}

impl std::error::Error for ImageError {}

/// A decoded image: dimensions plus straight-alpha RGBA8 pixels.
///
/// `rgba` is row-major, top-to-bottom, four bytes (`r`, `g`, `b`, `a`) per
/// pixel and always `width * height * 4` bytes long.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageResource {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl ImageResource {
    /// Build a resource from an existing, tightly packed RGBA8 buffer.
    ///
    /// The buffer length must be exactly `width * height * 4` bytes and both
    /// dimensions must be non-zero.
    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self, ImageError> {
        if width == 0 || height == 0 {
            return Err(ImageError::InvalidData(format!(
                "image has zero width or height ({width}x{height})"
            )));
        }
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or_else(|| ImageError::InvalidData("image dimensions overflow".to_string()))?;
        if rgba.len() != expected {
            return Err(ImageError::InvalidData(format!(
                "RGBA buffer is {} bytes, expected {expected}",
                rgba.len()
            )));
        }
        Ok(Self {
            width,
            height,
            rgba,
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// The packed straight-alpha RGBA8 pixels.
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    /// The pixel at `(x, y)`, or `None` when out of bounds.
    pub fn pixel(&self, x: u32, y: u32) -> Option<Color> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let index = ((y as usize) * self.width as usize + x as usize) * 4;
        Some(Color::rgba(
            self.rgba[index],
            self.rgba[index + 1],
            self.rgba[index + 2],
            self.rgba[index + 3],
        ))
    }
}

/// A failed `<img>` resource load. `url` is the resolved (or raw) reference
/// when one was known; `reason` is suitable for diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageFailure {
    pub url: Option<String>,
    pub reason: String,
}

/// Load state of one `<img>` element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageStatus {
    /// The resource was fetched and decoded.
    Loaded {
        url: String,
        resource: Arc<ImageResource>,
    },
    /// The resource could not be loaded or decoded; the page still renders.
    Failed(ImageFailure),
}

impl ImageStatus {
    /// Convenience constructor for a successful load.
    pub fn loaded(url: impl Into<String>, resource: ImageResource) -> Self {
        Self::Loaded {
            url: url.into(),
            resource: Arc::new(resource),
        }
    }

    /// Convenience constructor for a failed load.
    pub fn failed(url: Option<String>, reason: impl Into<String>) -> Self {
        Self::Failed(ImageFailure {
            url,
            reason: reason.into(),
        })
    }

    /// The decoded resource when the image loaded.
    pub fn resource(&self) -> Option<&Arc<ImageResource>> {
        match self {
            Self::Loaded { resource, .. } => Some(resource),
            Self::Failed(_) => None,
        }
    }

    /// The URL associated with this entry, if any.
    pub fn url(&self) -> Option<&str> {
        match self {
            Self::Loaded { url, .. } => Some(url),
            Self::Failed(failure) => failure.url.as_deref(),
        }
    }

    /// The failure details when the image did not load.
    pub fn failure(&self) -> Option<&ImageFailure> {
        match self {
            Self::Loaded { .. } => None,
            Self::Failed(failure) => Some(failure),
        }
    }

    pub fn is_loaded(&self) -> bool {
        matches!(self, Self::Loaded { .. })
    }
}

/// Decode PNG bytes with the default pixel limit ([`DEFAULT_MAX_IMAGE_PIXELS`]).
pub fn decode_png(bytes: &[u8]) -> Result<ImageResource, ImageError> {
    decode_png_with_pixel_limit(bytes, DEFAULT_MAX_IMAGE_PIXELS)
}

/// Decode PNG bytes into RGBA8, rejecting images above `max_pixels` decoded
/// pixels before allocating the pixel buffer.
///
/// Only the first frame of an animated PNG is decoded. The decoder runs with
/// a bounded allocation budget derived from `max_pixels`.
pub fn decode_png_with_pixel_limit(
    bytes: &[u8],
    max_pixels: u64,
) -> Result<ImageResource, ImageError> {
    if bytes.is_empty() {
        return Err(ImageError::InvalidData("empty image data".to_string()));
    }
    if !bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        return Err(ImageError::InvalidData(
            "data does not start with the PNG signature".to_string(),
        ));
    }

    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    decoder.set_limits(png::Limits {
        bytes: usize::try_from(max_pixels.saturating_mul(4).saturating_add(1024 * 1024))
            .unwrap_or(usize::MAX),
    });

    let mut reader = decoder.read_info().map_err(png_error)?;

    let (declared_width, declared_height) = {
        let info = reader.info();
        (info.width, info.height)
    };
    if declared_width == 0 || declared_height == 0 {
        return Err(ImageError::InvalidData(format!(
            "image has zero width or height ({declared_width}x{declared_height})"
        )));
    }
    let pixel_count = u64::from(declared_width) * u64::from(declared_height);
    if pixel_count > max_pixels {
        return Err(ImageError::TooLarge {
            width: declared_width,
            height: declared_height,
            max_pixels,
        });
    }

    let buffer_size = reader
        .output_buffer_size()
        .ok_or_else(|| ImageError::InvalidData("decoded image is too large".to_string()))?;
    let mut buffer = vec![0u8; buffer_size];
    let frame = reader.next_frame(&mut buffer).map_err(png_error)?;

    if frame.bit_depth != png::BitDepth::Eight {
        return Err(ImageError::Unsupported(format!(
            "bit depth {:?} (expected 8-bit output)",
            frame.bit_depth
        )));
    }

    let width = frame.width;
    let height = frame.height;
    let pixels = width as usize * height as usize;
    let data = &buffer[..frame.buffer_size()];

    let mut rgba = Vec::with_capacity(pixels * 4);
    match frame.color_type {
        png::ColorType::Rgba => {
            let expected = pixels * 4;
            let Some(bytes) = data.get(..expected) else {
                return Err(ImageError::InvalidData("truncated RGBA frame".to_string()));
            };
            rgba.extend_from_slice(bytes);
        }
        png::ColorType::Rgb => {
            let expected = pixels * 3;
            let Some(bytes) = data.get(..expected) else {
                return Err(ImageError::InvalidData("truncated RGB frame".to_string()));
            };
            for pixel in bytes.chunks_exact(3) {
                rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
            }
        }
        png::ColorType::Grayscale => {
            let Some(bytes) = data.get(..pixels) else {
                return Err(ImageError::InvalidData(
                    "truncated grayscale frame".to_string(),
                ));
            };
            for &gray in bytes {
                rgba.extend_from_slice(&[gray, gray, gray, 255]);
            }
        }
        png::ColorType::GrayscaleAlpha => {
            let expected = pixels * 2;
            let Some(bytes) = data.get(..expected) else {
                return Err(ImageError::InvalidData(
                    "truncated grayscale+alpha frame".to_string(),
                ));
            };
            for pixel in bytes.chunks_exact(2) {
                rgba.extend_from_slice(&[pixel[0], pixel[0], pixel[0], pixel[1]]);
            }
        }
        other => {
            return Err(ImageError::Unsupported(format!("PNG color type {other:?}")));
        }
    }

    ImageResource::from_rgba(width, height, rgba)
}

fn png_error(error: png::DecodingError) -> ImageError {
    match error {
        png::DecodingError::LimitsExceeded => {
            ImageError::Unsupported("image exceeds the decoder's allocation limits".to_string())
        }
        other => ImageError::InvalidData(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{encode_png_rgb, encode_png_rgba};

    #[test]
    fn decodes_rgba_png_pixels() {
        let pixels = vec![
            255, 0, 0, 255, // red
            0, 255, 0, 128, // half-transparent green
            0, 0, 255, 255, // blue
            255, 255, 255, 0, // transparent white
        ];
        let png = encode_png_rgba(2, 2, &pixels);
        let image = decode_png(&png).unwrap();
        assert_eq!((image.width(), image.height()), (2, 2));
        assert_eq!(image.pixel(0, 0), Some(Color::rgb(255, 0, 0)));
        assert_eq!(image.pixel(1, 0), Some(Color::rgba(0, 255, 0, 128)));
        assert_eq!(image.pixel(0, 1), Some(Color::rgb(0, 0, 255)));
        assert_eq!(image.pixel(1, 1), Some(Color::rgba(255, 255, 255, 0)));
        assert_eq!(image.pixel(2, 0), None);
        assert_eq!(image.rgba(), &pixels[..]);
    }

    #[test]
    fn expands_rgb_png_to_opaque_rgba() {
        let png = encode_png_rgb(1, 1, &[10, 20, 30]);
        let image = decode_png(&png).unwrap();
        assert_eq!(image.pixel(0, 0), Some(Color::rgb(10, 20, 30)));
        assert_eq!(image.rgba(), &[10, 20, 30, 255]);
    }

    #[test]
    fn rejects_non_png_garbage_and_oversized_images() {
        assert!(matches!(
            decode_png(b"not an image").unwrap_err(),
            ImageError::InvalidData(_)
        ));
        assert!(matches!(
            decode_png(&[]).unwrap_err(),
            ImageError::InvalidData(_)
        ));

        let png = encode_png_rgba(2, 2, &[0u8; 16]);
        let error = decode_png_with_pixel_limit(&png, 3).unwrap_err();
        assert_eq!(
            error,
            ImageError::TooLarge {
                width: 2,
                height: 2,
                max_pixels: 3,
            }
        );
        assert!(decode_png_with_pixel_limit(&png, 4).is_ok());
    }

    #[test]
    fn from_rgba_validates_length_and_dimensions() {
        assert!(ImageResource::from_rgba(1, 1, vec![1, 2, 3, 4]).is_ok());
        assert!(ImageResource::from_rgba(0, 1, Vec::new()).is_err());
        assert!(ImageResource::from_rgba(1, 1, vec![1, 2, 3]).is_err());
    }

    #[test]
    fn status_reports_resource_url_and_failure() {
        let image = ImageResource::from_rgba(1, 1, vec![1, 2, 3, 4]).unwrap();
        let loaded = ImageStatus::loaded("https://example.com/a.png", image);
        assert!(loaded.is_loaded());
        assert_eq!(loaded.url(), Some("https://example.com/a.png"));
        assert!(loaded.resource().is_some());
        assert!(loaded.failure().is_none());

        let failed = ImageStatus::failed(Some("https://example.com/b.png".to_string()), "HTTP 404");
        assert!(!failed.is_loaded());
        assert_eq!(failed.url(), Some("https://example.com/b.png"));
        assert!(failed.resource().is_none());
        assert_eq!(failed.failure().unwrap().reason, "HTTP 404");
    }
}
