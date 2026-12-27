//! Image attachments for coder prompts: decoding, previews, and the dialog
//! that shows one attached image at full size.

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use git_centola_core::protocol::{base64_decode, base64_encode};
use git_centola_types::AgentImage;

/// Maximum image file size accepted from a picker or the clipboard.
pub const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024;
/// Most images a single prompt may carry.
pub const MAX_IMAGES_PER_PROMPT: usize = 8;

/// Editable attachment list shared by the draft and follow-up composers.
#[derive(Default)]
pub struct PendingImages {
    pub images: Vec<PendingImage>,
}

/// One attachment queued for the next prompt. The preview texture is created
/// lazily on the first frame that shows it.
pub struct PendingImage {
    pub image: AgentImage,
    pub texture: Option<TextureHandle>,
}

impl PendingImages {
    pub fn is_empty(&self) -> bool {
        self.images.is_empty()
    }

    pub fn len(&self) -> usize {
        self.images.len()
    }

    pub fn clear(&mut self) {
        self.images.clear();
    }

    /// Decode a file from disk and queue it. Returns an error message when the
    /// file is unreadable, too large, or not a supported image.
    pub fn add_path(&mut self, path: &std::path::Path) -> Result<(), String> {
        if self.images.len() >= MAX_IMAGES_PER_PROMPT {
            return Err(format!("at most {MAX_IMAGES_PER_PROMPT} images per prompt"));
        }
        let bytes = std::fs::read(path)
            .map_err(|error| format!("could not read {}: {error}", path.display()))?;
        self.add_bytes(&bytes)
    }

    /// Queue already-encoded bytes (clipboard bitmap, test fixture).
    pub fn add_bytes(&mut self, bytes: &[u8]) -> Result<(), String> {
        if self.images.len() >= MAX_IMAGES_PER_PROMPT {
            return Err(format!("at most {MAX_IMAGES_PER_PROMPT} images per prompt"));
        }
        let image = encode_preview_image(bytes)?;
        self.images.push(PendingImage {
            image,
            texture: None,
        });
        Ok(())
    }

    /// Queue a decoded clipboard bitmap, encoding it as PNG for the model.
    pub fn add_color_image(&mut self, image: &ColorImage) -> Result<(), String> {
        if self.images.len() >= MAX_IMAGES_PER_PROMPT {
            return Err(format!("at most {MAX_IMAGES_PER_PROMPT} images per prompt"));
        }
        let bytes = encode_png(image)?;
        if bytes.len() > MAX_IMAGE_BYTES {
            return Err("the image is too large to attach".to_owned());
        }
        self.images.push(PendingImage {
            image: AgentImage {
                media_type: "image/png".to_owned(),
                data: base64_encode(&bytes),
            },
            texture: None,
        });
        Ok(())
    }

    pub fn agent_images(&self) -> Vec<AgentImage> {
        self.images.iter().map(|item| item.image.clone()).collect()
    }

    /// Ensure every queued image has a preview texture uploaded.
    pub fn ensure_textures(&mut self, ctx: &egui::Context) {
        for (index, item) in self.images.iter_mut().enumerate() {
            if item.texture.is_some() {
                continue;
            }
            if let Ok(color) = decode_image(&item.image) {
                let texture = ctx.load_texture(
                    format!("agent-attachment-{index}-{:x}", item.image.data.len()),
                    color,
                    TextureOptions::LINEAR,
                );
                item.texture = Some(texture);
            }
        }
    }
}

fn encode_preview_image(bytes: &[u8]) -> Result<AgentImage, String> {
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err("the image is too large to attach".to_owned());
    }
    let format = image::guess_format(bytes).map_err(|_| "not a supported image file".to_owned())?;
    let media_type = match format {
        image::ImageFormat::Png => "image/png",
        image::ImageFormat::Jpeg => "image/jpeg",
        _ => return Err("only PNG and JPEG images can be attached".to_owned()),
    };
    // Verify the image really decodes before attaching it.
    image::load_from_memory_with_format(bytes, format)
        .map_err(|_| "the image could not be decoded".to_owned())?;
    Ok(AgentImage {
        media_type: media_type.to_owned(),
        data: base64_encode(bytes),
    })
}

/// Decode an attached image into an egui texture source.
pub fn decode_image(image: &AgentImage) -> Result<ColorImage, String> {
    let bytes = base64_decode(&image.data).ok_or_else(|| "invalid image data".to_owned())?;
    let decoded =
        image::load_from_memory(&bytes).map_err(|_| "the image could not be decoded".to_owned())?;
    let rgba = decoded.to_rgba8();
    let resolution = [rgba.width() as usize, rgba.height() as usize];
    Ok(ColorImage::from_rgba_unmultiplied(
        resolution,
        rgba.as_raw(),
    ))
}

/// Encode a clipboard bitmap as PNG so it can be sent to a model.
fn encode_png(image: &ColorImage) -> Result<Vec<u8>, String> {
    let [width, height] = image.resolution();
    let mut rgba = Vec::with_capacity(width * height * 4);
    for pixel in image.pixels() {
        rgba.extend_from_slice(&pixel.to_srgba_unmultiplied());
    }
    let buffer = image::RgbaImage::from_raw(width as u32, height as u32, rgba)
        .ok_or_else(|| "the clipboard image is invalid".to_owned())?;
    let mut bytes = std::io::Cursor::new(Vec::new());
    buffer
        .write_to(&mut bytes, image::ImageFormat::Png)
        .map_err(|error| format!("could not encode the image: {error}"))?;
    Ok(bytes.into_inner())
}

/// Small clickable thumbnail of an attached image. Clicking it opens the
/// viewer dialog.
pub fn thumbnail(
    ui: &mut egui::Ui,
    texture: &TextureHandle,
    size: f32,
    label: &str,
) -> egui::Response {
    ui.add(
        egui::Image::from_texture(texture)
            .fit_to_exact_size(egui::vec2(size, size))
            .corner_radius(egui::CornerRadius::same(4))
            .alt_text(label)
            .sense(egui::Sense::click()),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Full-size viewer shown as a modal dialog over the conversation. Returns
/// false once the dialog was dismissed.
pub fn show_viewer(
    ctx: &egui::Context,
    image: &AgentImage,
    title: &str,
    texture: Option<&TextureHandle>,
) -> bool {
    let texture = match texture {
        Some(texture) => Some(texture.clone()),
        None => decode_image(image).ok().map(|color| {
            ctx.load_texture_cached(
                "agent-image-dialog",
                egui::Id::unique("agent-image-dialog")
                    .with((image.media_type.as_str(), image.data.len())),
                color,
                TextureOptions::LINEAR,
            )
        }),
    };
    let response =
        super::super::dialogs::show_modal(ctx, egui::Id::unique("agent-image-dialog"), |ui| {
            let close = super::super::dialogs::header(ui, title, &image.media_type);
            if let Some(texture) = &texture {
                let size = texture.resolution_vec2();
                let max = ctx.content_rect().size() * egui::vec2(0.8, 0.72);
                let scale = (max.x / size.x).min(max.y / size.y).min(1.0);
                let display = (size * scale).max(egui::vec2(64.0, 64.0));
                ui.add(egui::Image::from_texture(texture).fit_to_exact_size(display));
            } else {
                ui.weak("The image could not be decoded.");
            }
            close
        });
    !(response.inner || response.should_close())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_bytes() -> Vec<u8> {
        let image = image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 255]));
        let mut bytes = std::io::Cursor::new(Vec::new());
        image
            .write_to(&mut bytes, image::ImageFormat::Png)
            .expect("encode");
        bytes.into_inner()
    }

    #[test]
    fn attaches_png_bytes_as_base64_data() {
        let mut pending = PendingImages::default();
        pending.add_bytes(&png_bytes()).expect("attach");
        assert_eq!(pending.len(), 1);
        let image = pending.agent_images().pop().expect("image");
        assert_eq!(image.media_type, "image/png");
        let decoded = decode_image(&image).expect("decode");
        assert_eq!(decoded.resolution(), [2, 2]);
        assert_eq!(
            decoded.pixels()[0].to_srgba_unmultiplied(),
            [255, 0, 0, 255]
        );
    }

    #[test]
    fn rejects_non_image_bytes_and_limits_the_count() {
        let mut pending = PendingImages::default();
        assert!(pending.add_bytes(b"not an image").is_err());
        for _ in 0..MAX_IMAGES_PER_PROMPT {
            pending.add_bytes(&png_bytes()).expect("attach");
        }
        assert!(pending.add_bytes(&png_bytes()).is_err());
    }

    #[test]
    fn encodes_a_clipboard_bitmap_as_png() {
        let color = ColorImage::from_rgba_unmultiplied([1, 1], &[0, 255, 0, 255]);
        let mut pending = PendingImages::default();
        pending.add_color_image(&color).expect("attach");
        let image = pending.agent_images().pop().expect("image");
        assert_eq!(image.media_type, "image/png");
        let decoded = decode_image(&image).expect("decode");
        assert_eq!(
            decoded.pixels()[0].to_srgba_unmultiplied(),
            [0, 255, 0, 255]
        );
    }
}
