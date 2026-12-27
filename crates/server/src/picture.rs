//! Flyers and posters as pictures (ADR 0028): made small, read once by a model that can see,
//! and gone. They are never stored or handed on. The one exception is the picture an exhibition's
//! page offers for links to it, see `preview.rs`.

use crate::agent::{self, Model};
use crate::reader::ReadError;
use crate::App;
use base64::Engine;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use std::io::Cursor;
use url::Url;

/// Enough to read small print, and what most models look at anyway.
const LONGEST_SIDE: u32 = 1600;
/// Smaller pictures are logos and buttons.
pub const SMALLEST_SIDE: u32 = 300;

/// The picture upright, small and without its metadata: photos know where they were taken.
/// `None`: not a picture we can read.
pub fn prepare(bytes: &[u8]) -> Option<Vec<u8>> {
    shrink(bytes, LONGEST_SIDE).map(|p| p.0)
}

/// The same with another longest side: (JPEG, width, height).
pub fn shrink(bytes: &[u8], longest: u32) -> Option<(Vec<u8>, u32, u32)> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_000);
    limits.max_image_height = Some(16_000);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let turned = decoder.orientation().ok()?;
    let mut picture = DynamicImage::from_decoder(decoder).ok()?;
    if picture.width().max(picture.height()) > longest {
        picture = picture.thumbnail(longest, longest);
    }
    picture.apply_orientation(turned);
    // What is transparent would turn black.
    let mut paper = image::RgbaImage::from_pixel(
        picture.width(),
        picture.height(),
        image::Rgba([255, 255, 255, 255]),
    );
    image::imageops::overlay(&mut paper, &picture.to_rgba8(), 0, 0);
    let (width, height) = paper.dimensions();
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(paper)
        .to_rgb8()
        .write_to(&mut out, ImageFormat::Jpeg)
        .ok()?;
    Some((out.into_inner(), width, height))
}

/// The colour that leads in a picture, as #rrggbb: of all hues the one with the most colour in
/// it, not the grey of a wall or the white of a page. A picture without colours gives its grey.
pub fn leading(jpeg: &[u8]) -> Option<String> {
    const HUES: usize = 18;
    let small = image::load_from_memory(jpeg).ok()?.thumbnail(64, 64);
    // Weight and weighted sums of red, green and blue.
    let mut hues = [[0f32; 4]; HUES];
    let mut all = [0f32; 4];
    for p in small.to_rgb8().pixels() {
        let [r, g, b] = p.0.map(f32::from);
        let (most, least) = (r.max(g).max(b), r.min(g).min(b));
        let chroma = most - least;
        let add = |sums: &mut [f32; 4], weight: f32| {
            for (sum, v) in sums.iter_mut().zip([1.0, r, g, b]) {
                *sum += v * weight;
            }
        };
        add(&mut all, 1.0);
        if chroma < 24.0 {
            continue;
        }
        let sixth = if most == r {
            ((g - b) / chroma).rem_euclid(6.0)
        } else if most == g {
            (b - r) / chroma + 2.0
        } else {
            (r - g) / chroma + 4.0
        };
        let i = (sixth / 6.0 * HUES as f32) as usize % HUES;
        add(&mut hues[i], chroma / 255.0);
    }
    let best = hues.iter().max_by(|a, b| a[0].total_cmp(&b[0]))?;
    // A red dot on a grey wall does not lead.
    let sums = if best[0] > all[0] * 0.02 { best } else { &all };
    let [r, g, b] = [1, 2, 3].map(|i| (sums[i] / sums[0].max(f32::EPSILON)).round() as u8);
    Some(format!("#{r:02x}{g:02x}{b:02x}"))
}

/// The picture as models take it.
pub fn address(jpeg: &[u8]) -> String {
    let data = base64::engine::general_purpose::STANDARD.encode(jpeg);
    format!("data:image/jpeg;base64,{data}")
}

/// The words on a picture. Costs one question.
pub async fn words(app: &App, model: &Model, jpeg: &[u8]) -> Result<String, ReadError> {
    agent::look(app, model, &address(jpeg)).await
}

/// A picture of a website, ready to be shown. `None`: too small for a programme.
pub async fn fetch(app: &App, url: Url) -> Result<Option<String>, ReadError> {
    let bytes = app.reader.allowed_bytes(url).await?;
    let made = tokio::task::spawn_blocking(move || {
        let (w, h) = image::ImageReader::new(Cursor::new(&bytes))
            .with_guessed_format()
            .ok()?
            .into_dimensions()
            .ok()?;
        (w.min(h) >= SMALLEST_SIDE).then(|| prepare(&bytes))?
    });
    Ok(made.await.ok().flatten().map(|jpeg| address(&jpeg)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_leads() {
        let of = |dye: [u8; 3], share: u32| {
            let picture = image::RgbImage::from_fn(100, 100, |x, _| {
                image::Rgb(if x < share { dye } else { [230, 230, 228] })
            });
            let mut png = Cursor::new(Vec::new());
            picture.write_to(&mut png, ImageFormat::Png).unwrap();
            leading(png.get_ref()).unwrap()
        };
        assert_eq!(of([200, 40, 30], 50), "#c8281e");
        assert!(of([200, 40, 30], 1).starts_with("#e"), "only a speck");
        assert_eq!(of([90, 90, 90], 100), "#5a5a5a");
    }

    #[test]
    fn pictures_become_small() {
        let mut png = Cursor::new(Vec::new());
        DynamicImage::new_rgba8(3200, 800)
            .write_to(&mut png, ImageFormat::Png)
            .unwrap();
        let small = image::load_from_memory(&prepare(png.get_ref()).unwrap()).unwrap();
        assert_eq!((small.width(), small.height()), (1600, 400));
        assert_eq!(small.to_rgb8().get_pixel(5, 5).0, [255, 255, 255]);
        assert!(prepare(b"<svg/>").is_none());
    }
}
