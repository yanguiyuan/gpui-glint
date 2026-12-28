use super::*;

pub(super) const MAX_PASTE_IMAGE_BYTES: usize = 20 * 1024 * 1024;

/// An image pasted into the editor, holding the clipboard's encoded bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PastedImage(pub(super) Arc<gpui::Image>);

impl PastedImage {
    pub fn new(format: ImageFormat, bytes: Vec<u8>) -> Self {
        Self(Arc::new(gpui::Image::from_bytes(format, bytes)))
    }

    /// Encoded format of the clipboard bytes, e.g. TIFF for macOS screenshots.
    pub fn format(&self) -> ImageFormat {
        self.0.format
    }

    pub fn media_type(&self) -> &'static str {
        self.0.format.mime_type()
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0.bytes
    }

    /// Render source for `img()` previews, sharing the encoded bytes.
    pub fn source(&self) -> ImageSource {
        ImageSource::Image(self.0.clone())
    }

    pub(crate) fn thumbnail_source(&self) -> ImageSource {
        let image = self.0.clone();
        ImageSource::Custom(Arc::new(move |window, cx| {
            window.use_asset::<AttachmentThumbnail>(&image, cx)
        }))
    }

    pub(crate) fn remove_thumbnail(&self, cx: &mut App) {
        cx.remove_asset::<AttachmentThumbnail>(&self.0);
    }
}

pub(super) struct AttachmentThumbnail;

impl gpui::Asset for AttachmentThumbnail {
    type Source = Arc<gpui::Image>;
    type Output = Result<Arc<gpui::RenderImage>, gpui::ImageCacheError>;

    fn load(
        source: Self::Source,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let renderer = cx.svg_renderer();
        async move {
            let decoded = source.to_image_data(renderer)?;
            let frames = (0..decoded.frame_count())
                .filter_map(|index| {
                    let size = decoded.size(index);
                    let (width, height) = (u32::from(size.width), u32::from(size.height));
                    let pixels = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(
                        width,
                        height,
                        decoded.as_bytes(index)?,
                    )?;
                    let side = width.min(height);
                    let crop = image::imageops::crop_imm(
                        &pixels,
                        (width - side) / 2,
                        (height - side) / 2,
                        side,
                        side,
                    );
                    // GPUI supplies BGRA pixels. Resizing each channel preserves that order.
                    // The composer displays a 48 px preview. Keep two device pixels per point.
                    let extent = side.min(96);
                    let thumb = if side > 192 {
                        let pre = image::imageops::resize(
                            &*crop,
                            192,
                            192,
                            image::imageops::FilterType::Nearest,
                        );
                        image::imageops::thumbnail(&pre, extent, extent)
                    } else {
                        image::imageops::thumbnail(&*crop, extent, extent)
                    };
                    Some(image::Frame::from_parts(thumb, 0, 0, decoded.delay(index)))
                })
                .collect::<Vec<_>>();
            if frames.is_empty() {
                return Err(gpui::ImageCacheError::Asset("无法生成附件预览".into()));
            }
            Ok(Arc::new(gpui::RenderImage::new(frames)))
        }
    }
}

impl From<&gpui::Image> for PastedImage {
    fn from(image: &gpui::Image) -> Self {
        Self(Arc::new(image.clone()))
    }
}


/// File paths and embedded bitmaps can represent the same clipboard image.
/// Prefer the original files, falling back to embedded images for screenshots.
pub(super) fn clipboard_images(item: ClipboardItem) -> Result<Vec<PastedImage>, String> {
    let mut images = Vec::new();
    let mut paths_seen = std::collections::HashSet::new();
    for entry in item.entries() {
        if let ClipboardEntry::ExternalPaths(paths) = entry {
            for path in paths.paths() {
                if paths_seen.insert(path)
                    && let Some(image) = image_file(path)?
                {
                    images.push(image);
                    if images.len() > 16 {
                        return Err("一次最多粘贴 16 张图片".into());
                    }
                }
            }
        }
    }
    if images.is_empty() {
        for entry in item.entries {
            if let ClipboardEntry::Image(image) = entry {
                if image.bytes.len() > MAX_PASTE_IMAGE_BYTES {
                    return Err("图片原始数据超过 20MB".into());
                }
                images.push(PastedImage(Arc::new(image)));
            }
        }
    }
    if images.len() > 16 {
        return Err("一次最多粘贴 16 张图片".into());
    }
    if images
        .iter()
        .map(|image| image.bytes().len())
        .sum::<usize>()
        > 64 * 1024 * 1024
    {
        return Err("图片原始数据总量超过 64MB".into());
    }
    Ok(images)
}

pub(super) fn image_file(path: &Path) -> Result<Option<PastedImage>, String> {
    use std::io::Read;
    let Some(format) = image_format_for(path) else {
        return Ok(None);
    };
    let file = std::fs::File::open(path).map_err(|_| "无法读取粘贴的图片文件")?;
    if file.metadata().map_err(|_| "无法读取图片信息")?.len() > MAX_PASTE_IMAGE_BYTES as u64
    {
        return Err("图片原始数据超过 20MB".into());
    }
    let mut bytes = Vec::new();
    file.take(MAX_PASTE_IMAGE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "无法读取图片")?;
    if bytes.len() > MAX_PASTE_IMAGE_BYTES {
        return Err("图片原始数据超过 20MB".into());
    }
    Ok(Some(PastedImage::new(format, bytes)))
}

pub(super) fn image_format_for(path: &Path) -> Option<ImageFormat> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match extension.as_str() {
        "png" => ImageFormat::Png,
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "webp" => ImageFormat::Webp,
        "gif" => ImageFormat::Gif,
        "svg" => ImageFormat::Svg,
        "bmp" => ImageFormat::Bmp,
        "tif" | "tiff" => ImageFormat::Tiff,
        "ico" => ImageFormat::Ico,
        "pbm" | "ppm" | "pgm" => ImageFormat::Pnm,
        _ => return None,
    })
}

