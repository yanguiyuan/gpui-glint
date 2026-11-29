use std::{
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr::NonNull,
    sync::Arc,
};

use futures::channel::oneshot;
use gpui::RenderImage;
use objc2_core_foundation::{
    CFBoolean, CFData, CFDictionary, CFNumber, CFRetained, CFString, CFType, CFURL, CGPoint,
    CGRect, CGSize,
};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGDataProvider, CGImage, CGImageAlphaInfo,
    CGPDFBox, CGPDFDocument, CGPDFPage, kCGColorSpaceSRGB,
};

pub(crate) const MAX_EDGE: u32 = 4096;
pub(crate) type Raster = Arc<RenderImage>;

#[derive(Clone)]
pub(crate) enum Source {
    Local(PathBuf),
    Bytes(Arc<[u8]>),
}

fn file_url(path: &Path) -> Option<CFRetained<CFURL>> {
    let bytes = path.as_os_str().as_bytes();
    let len = isize::try_from(bytes.len()).ok()?;
    // SAFETY: The file-system representation is a live byte slice of length len.
    unsafe { CFURL::from_file_system_representation(None, bytes.as_ptr(), len, false) }
}

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageSourceCreateWithURL(
        url: &CFURL,
        options: Option<&CFDictionary>,
    ) -> Option<NonNull<CFType>>;
    fn CGImageSourceCreateWithData(
        data: &CFData,
        options: Option<&CFDictionary>,
    ) -> Option<NonNull<CFType>>;
    fn CGImageSourceCreateThumbnailAtIndex(
        source: &CFType,
        index: usize,
        options: Option<&CFDictionary>,
    ) -> Option<NonNull<CGImage>>;
    static kCGImageSourceCreateThumbnailFromImageAlways: &'static CFString;
    static kCGImageSourceCreateThumbnailWithTransform: &'static CFString;
    static kCGImageSourceThumbnailMaxPixelSize: &'static CFString;
}

pub(crate) fn decode_photo(input: &Source, edge: u32) -> Option<Raster> {
    // SAFETY: ImageIO retains the data or URL as needed. Its result follows the Create rule.
    let source = unsafe {
        let source = match input {
            Source::Local(path) => {
                let url = file_url(path)?;
                CGImageSourceCreateWithURL(&url, None)
            }
            Source::Bytes(bytes) => CGImageSourceCreateWithData(&CFData::from_bytes(bytes), None),
        }?;
        CFRetained::from_raw(source)
    };
    let yes = CFBoolean::new(true);
    let limit = CFNumber::new_i32(edge.min(MAX_EDGE) as i32);
    // SAFETY: These dictionary keys are ImageIO framework constants.
    let keys = unsafe {
        [
            kCGImageSourceCreateThumbnailFromImageAlways,
            kCGImageSourceCreateThumbnailWithTransform,
            kCGImageSourceThumbnailMaxPixelSize,
        ]
    };
    let values: [&CFType; 3] = [yes.as_ref(), yes.as_ref(), limit.as_ref()];
    let options = CFDictionary::from_slices(&keys, &values);
    // SAFETY: The source and typed options dictionary are live for the call.
    let image = unsafe {
        CFRetained::from_raw(CGImageSourceCreateThumbnailAtIndex(
            &source,
            0,
            Some(options.as_opaque()),
        )?)
    };
    let width = u32::try_from(CGImage::width(Some(&image))).ok()?;
    let height = u32::try_from(CGImage::height(Some(&image))).ok()?;
    bitmap(width, height, |context, bounds| {
        CGContext::draw_image(Some(context), bounds, Some(&image));
    })
}

fn bitmap(width: u32, height: u32, draw: impl FnOnce(&CGContext, CGRect)) -> Option<Raster> {
    if width == 0 || height == 0 || width.max(height) > MAX_EDGE {
        return None;
    }
    // SAFETY: This is the framework's process-lifetime sRGB name.
    let color = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))?;
    let stride = width as usize * 4;
    let mut data = vec![0; stride * height as usize];
    // SAFETY: The buffer has exactly the specified stride and height and outlives the context.
    let context = unsafe {
        CGBitmapContextCreate(
            data.as_mut_ptr().cast(),
            width as usize,
            height as usize,
            8,
            stride,
            Some(&color),
            CGImageAlphaInfo::NoneSkipLast.0,
        )
    }?;
    draw(
        &context,
        CGRect::new(
            CGPoint::new(0., 0.),
            CGSize::new(width.into(), height.into()),
        ),
    );
    CGContext::flush(Some(&context));
    drop(context);
    for pixel in data.chunks_exact_mut(4) {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    let buffer = image::RgbaImage::from_raw(width, height, data)?;
    Some(Arc::new(RenderImage::new([image::Frame::new(buffer)])))
}

struct PageRequest {
    page: usize,
    width: u32,
    answer: oneshot::Sender<Option<Raster>>,
}

pub(crate) struct Pdf {
    pub pages: Vec<(f32, f32)>,
    commands: std::sync::mpsc::Sender<PageRequest>,
}

impl Pdf {
    pub async fn open(source: Source) -> Result<Self, String> {
        let (commands, requests) = std::sync::mpsc::channel::<PageRequest>();
        let (send_pages, pages) = oneshot::channel();
        std::thread::Builder::new()
            .name("glint-pdf".into())
            .spawn(move || {
                // CoreGraphics document and page access stay on this worker.
                let Some((document, pages)) = read_pdf(source) else {
                    let _ = send_pages.send(Err("无法打开 PDF，文件可能已加密或损坏".to_owned()));
                    return;
                };
                if send_pages.send(Ok(pages)).is_err() {
                    return;
                }
                for request in requests {
                    if !request.answer.is_canceled() {
                        let image = render_page(&document, request.page, request.width);
                        let _ = request.answer.send(image);
                    }
                }
            })
            .map_err(|err| format!("无法启动 PDF 预览：{err}"))?;
        let pages = pages.await.map_err(|_| "PDF 预览已关闭".to_owned())??;
        Ok(Self { pages, commands })
    }

    pub fn request(&self, page: usize, width: u32) -> oneshot::Receiver<Option<Raster>> {
        let (answer, result) = oneshot::channel();
        let _ = self.commands.send(PageRequest {
            page,
            width,
            answer,
        });
        result
    }
}

fn read_pdf(source: Source) -> Option<(CFRetained<CGPDFDocument>, Vec<(f32, f32)>)> {
    let document = match source {
        Source::Local(path) => {
            let url = file_url(&path)?;
            CGPDFDocument::with_url(Some(&url))?
        }
        Source::Bytes(bytes) => {
            let data = CFData::from_bytes(&bytes);
            let provider = CGDataProvider::with_cf_data(Some(&data))?;
            CGPDFDocument::with_provider(Some(&provider))?
        }
    };
    if CGPDFDocument::is_encrypted(Some(&document)) && !CGPDFDocument::is_unlocked(Some(&document))
    {
        return None;
    }
    let count = CGPDFDocument::number_of_pages(Some(&document));
    if count == 0 || count > 100_000 {
        return None;
    }
    let pages = (1..=count)
        .map(|index| {
            let page = CGPDFDocument::page(Some(&document), index)?;
            let (_, _, width, height) = page_dimensions(&page)?;
            Some((1000., (1000. * (height / width).clamp(0.005, 200.)) as f32))
        })
        .collect::<Option<Vec<_>>>()?;
    Some((document, pages))
}

fn page_dimensions(page: &CGPDFPage) -> Option<(CGRect, i32, f64, f64)> {
    let crop = CGPDFPage::box_rect(Some(page), CGPDFBox::CropBox);
    let rotation = CGPDFPage::rotation_angle(Some(page)).rem_euclid(360);
    let (mut width, mut height) = (crop.size.width.abs(), crop.size.height.abs());
    if rotation % 180 != 0 {
        std::mem::swap(&mut width, &mut height);
    }
    (width.is_finite() && height.is_finite() && width > 0. && height > 0.)
        .then_some((crop, rotation, width, height))
}

fn render_page(document: &CGPDFDocument, index: usize, width: u32) -> Option<Raster> {
    let page = CGPDFDocument::page(Some(document), index + 1)?;
    let (crop, rotation, pw, ph) = page_dimensions(&page)?;
    let scale = (f64::from(width) / pw).min(f64::from(MAX_EDGE) / pw.max(ph));
    let w = (pw * scale).ceil().max(1.) as u32;
    let h = (ph * scale).ceil().max(1.) as u32;
    bitmap(w, h, |context, full| {
        let ctx = Some(context);
        CGContext::set_rgb_fill_color(ctx, 1., 1., 1., 1.);
        CGContext::fill_rect(ctx, full);
        CGContext::translate_ctm(ctx, f64::from(w) / 2., f64::from(h) / 2.);
        CGContext::rotate_ctm(ctx, -f64::from(rotation).to_radians());
        CGContext::scale_ctm(ctx, scale, scale);
        let center = crop.mid();
        CGContext::translate_ctm(ctx, -center.x, -center.y);
        CGContext::clip_to_rect(ctx, crop);
        CGContext::draw_pdf_page(ctx, Some(&page));
    })
}
