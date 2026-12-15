//! macOS decoders operate on bounded in-memory data. No document scripts or URLs are opened.
use super::super::archive::crc;
use super::super::Result;
use std::ffi::{c_char, c_void, CStr};
use std::ptr::NonNull;

type Ref = *const c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct Point {
    x: f64,
    y: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Size {
    width: f64,
    height: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Rect {
    origin: Point,
    size: Size,
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(obj: Ref);
    fn CFDataCreate(allocator: Ref, bytes: *const u8, len: isize) -> Ref;
    fn CFDictionaryGetValue(dictionary: Ref, key: Ref) -> Ref;
    fn CFNumberGetValue(value: Ref, kind: isize, out: *mut c_void) -> bool;
    fn CFStringGetCString(value: Ref, out: *mut c_char, size: isize, encoding: u32) -> bool;
}
#[link(name = "ImageIO", kind = "framework")]
extern "C" {
    static kCGImagePropertyPixelWidth: Ref;
    static kCGImagePropertyPixelHeight: Ref;
    fn CGImageSourceCreateWithData(data: Ref, options: Ref) -> Ref;
    fn CGImageSourceGetType(source: Ref) -> Ref;
    fn CGImageSourceGetCount(source: Ref) -> usize;
    fn CGImageSourceGetStatus(source: Ref) -> i32;
    fn CGImageSourceGetStatusAtIndex(source: Ref, i: usize) -> i32;
    fn CGImageSourceCopyPropertiesAtIndex(source: Ref, i: usize, options: Ref) -> Ref;
    fn CGImageSourceCreateImageAtIndex(source: Ref, i: usize, options: Ref) -> Ref;
}
#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGColorSpaceCreateDeviceRGB() -> Ref;
    fn CGBitmapContextCreate(
        data: *mut u8,
        width: usize,
        height: usize,
        bits: usize,
        stride: usize,
        space: Ref,
        flags: u32,
    ) -> Ref;
    fn CGContextSetRGBFillColor(ctx: Ref, r: f64, g: f64, b: f64, a: f64);
    fn CGContextFillRect(ctx: Ref, rect: Rect);
    fn CGContextDrawImage(ctx: Ref, rect: Rect, image: Ref);
    fn CGContextConcatCTM(ctx: Ref, transform: Transform);
    fn CGDataProviderCreateWithCFData(data: Ref) -> Ref;
    fn CGPDFDocumentCreateWithProvider(provider: Ref) -> Ref;
    fn CGPDFDocumentGetNumberOfPages(doc: Ref) -> usize;
    fn CGPDFDocumentIsEncrypted(doc: Ref) -> bool;
    fn CGPDFDocumentGetPage(doc: Ref, page: usize) -> Ref;
    fn CGPDFPageGetBoxRect(page: Ref, kind: i32) -> Rect;
    fn CGPDFPageGetDrawingTransform(
        page: Ref,
        kind: i32,
        rect: Rect,
        rotate: i32,
        preserve: bool,
    ) -> Transform;
    fn CGContextDrawPDFPage(ctx: Ref, page: Ref);
}
#[repr(C)]
struct Transform {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    tx: f64,
    ty: f64,
}

#[link(name = "PDFKit", kind = "framework")]
extern "C" {}
#[link(name = "objc")]
extern "C" {
    fn objc_getClass(name: *const c_char) -> Ref;
    fn sel_registerName(name: *const c_char) -> Ref;
    fn objc_msgSend();
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
}

struct Owned(NonNull<c_void>);
impl Owned {
    fn new(object: Ref) -> Result<Self> {
        NonNull::new(object.cast_mut())
            .map(Self)
            .ok_or("파일을 디코딩할 수 없습니다.".into())
    }
    fn get(&self) -> Ref {
        self.0.as_ptr()
    }
}
impl Drop for Owned {
    fn drop(&mut self) {
        unsafe {
            CFRelease(self.get());
        }
    }
}

fn null() -> Ref {
    std::ptr::null()
}

fn dims(w: i64, h: i64) -> Result<(usize, usize)> {
    if w < 1 || h < 1 || w > 16_384 || h > 16_384 || w * h > 32_000_000 {
        return Err("이미지 해상도 한도를 초과했습니다.".into());
    }
    Ok((w as usize, h as usize))
}

fn rectangle(w: usize, h: usize) -> Rect {
    Rect {
        origin: Point { x: 0.0, y: 0.0 },
        size: Size {
            width: w as f64,
            height: h as f64,
        },
    }
}

fn scaled(w: f64, h: f64, limit: f64) -> (usize, usize) {
    let scale = (limit / w.max(h)).min(1.0);
    (
        (w * scale).round().max(1.0) as usize,
        (h * scale).round().max(1.0) as usize,
    )
}

fn bitmap(w: usize, h: usize, draw: impl FnOnce(Ref, Rect)) -> Result<Vec<u8>> {
    let mut rgba = vec![0; w * h * 4];
    let space = Owned::new(unsafe { CGColorSpaceCreateDeviceRGB() })?;
    {
        // Keep the backing slice, color space, and context alive until drawing finishes.
        let ctx = Owned::new(unsafe {
            CGBitmapContextCreate(rgba.as_mut_ptr(), w, h, 8, w * 4, space.get(), 1 | 0x4000)
        })?;
        let bounds = rectangle(w, h);
        unsafe {
            CGContextSetRGBFillColor(ctx.get(), 1.0, 1.0, 1.0, 1.0);
            CGContextFillRect(ctx.get(), bounds);
        }
        draw(ctx.get(), bounds);
    }
    Ok(rgba)
}

fn append_png(png: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    png.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let from = png.len();
    png.extend_from_slice(kind);
    png.extend_from_slice(data);
    png.extend_from_slice(&crc(&png[from..]).to_be_bytes());
}

fn png(w: usize, h: usize, rgba: &[u8]) -> Vec<u8> {
    let mut pixels = Vec::with_capacity(h * (w * 3 + 1));
    for row in rgba.chunks_exact(w * 4) {
        pixels.push(0);
        for pixel in row.chunks_exact(4) {
            pixels.extend_from_slice(&pixel[..3]);
        }
    }
    // Stored DEFLATE blocks are sufficient for the size-bounded previews.
    let mut compressed = vec![0x78, 0x01];
    let (mut a, mut b) = (1u32, 0u32);
    let chunks = pixels.chunks(65535);
    let n = chunks.len();
    for (index, chunk) in chunks.enumerate() {
        compressed.push(u8::from(index + 1 == n));
        let count = chunk.len() as u16;
        compressed.extend_from_slice(&count.to_le_bytes());
        compressed.extend_from_slice(&(!count).to_le_bytes());
        compressed.extend_from_slice(chunk);
        for &x in chunk {
            a = (a + u32::from(x)) % 65521;
            b = (b + a) % 65521;
        }
    }
    compressed.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::new();
    header.extend_from_slice(&(w as u32).to_be_bytes());
    header.extend_from_slice(&(h as u32).to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    append_png(&mut png, b"IHDR", &header);
    append_png(&mut png, b"IDAT", &compressed);
    append_png(&mut png, b"IEND", &[]);
    png
}

pub(super) fn image(
    bytes: &[u8],
    format: &str,
    preview: bool,
) -> Result<(String, Option<Vec<u8>>)> {
    // Copy the input to immutable CFData; never give a decoder a workspace path.
    let data = Owned::new(unsafe { CFDataCreate(null(), bytes.as_ptr(), bytes.len() as isize) })?;
    let source = Owned::new(unsafe { CGImageSourceCreateWithData(data.get(), null()) })?;
    let mut mime = [0i8; 64];
    let kind = unsafe { CGImageSourceGetType(source.get()) };
    if kind.is_null()
        || !unsafe {
            CFStringGetCString(
                kind,
                mime.as_mut_ptr().cast(),
                mime.len() as isize,
                0x08000100,
            )
        }
    {
        return Err("이미지 형식을 확인할 수 없습니다.".into());
    }
    let mime = unsafe { CStr::from_ptr(mime.as_ptr().cast()) }.to_string_lossy();
    let expected = match format {
        "png" => "public.png",
        "jpg" | "jpeg" => "public.jpeg",
        "gif" => "com.compuserve.gif",
        "webp" => "org.webmproject.webp",
        _ => "",
    };
    if mime != expected {
        return Err("파일 확장자와 실제 이미지 형식이 다릅니다.".into());
    }
    let frames = unsafe { CGImageSourceGetCount(source.get()) };
    if !(1..=500).contains(&frames) || unsafe { CGImageSourceGetStatus(source.get()) } != 0 {
        return Err("이미지가 손상되었거나 프레임 한도를 초과했습니다.".into());
    }
    let mut first = None;
    let mut png_data = None;
    let mut pixels = 0usize;
    for index in 0..frames {
        let props =
            Owned::new(unsafe { CGImageSourceCopyPropertiesAtIndex(source.get(), index, null()) })?;
        let prop = |key| {
            let mut value = 0i64;
            let v = unsafe { CFDictionaryGetValue(props.get(), key) };
            if !v.is_null() {
                unsafe {
                    CFNumberGetValue(v, 4, (&mut value as *mut i64).cast());
                }
            }
            value
        };
        let (w, h) = dims(
            prop(unsafe { kCGImagePropertyPixelWidth }),
            prop(unsafe { kCGImagePropertyPixelHeight }),
        )?;
        pixels += w * h;
        if pixels > 36_000_000 || unsafe { CGImageSourceGetStatusAtIndex(source.get(), index) } != 0
        {
            return Err("이미지 프레임을 안전하게 열 수 없습니다.".into());
        }
        let image =
            Owned::new(unsafe { CGImageSourceCreateImageAtIndex(source.get(), index, null()) })?;
        let (draw_w, draw_h) = if preview && index == 0 {
            scaled(w as f64, h as f64, 1024.0)
        } else {
            (1, 1)
        };
        let rgba = bitmap(draw_w, draw_h, |ctx, bounds| unsafe {
            CGContextDrawImage(ctx, bounds, image.get());
        })?;
        if index == 0 {
            first = Some((w, h));
            if preview {
                png_data = Some(png(draw_w, draw_h, &rgba));
            }
        }
    }
    let (w, h) = first.ok_or("Empty image")?;
    Ok((format!("{w}x{h}, {frames} frames"), png_data))
}

struct TextDoc {
    obj: Ref,
    pool: *mut c_void,
}
impl TextDoc {
    fn new(data: Ref) -> Self {
        // Objective-C selectors are invoked with their documented ABI signatures.
        let pool = unsafe { objc_autoreleasePoolPush() };
        let class = unsafe { objc_getClass(c"PDFDocument".as_ptr()) };
        let obj = if class.is_null() {
            null()
        } else {
            unsafe {
                let send: unsafe extern "C" fn(Ref, Ref) -> Ref =
                    std::mem::transmute(objc_msgSend as *const ());
                let init: unsafe extern "C" fn(Ref, Ref, Ref) -> Ref =
                    std::mem::transmute(objc_msgSend as *const ());
                let instance = send(class, sel_registerName(c"alloc".as_ptr()));
                init(instance, sel_registerName(c"initWithData:".as_ptr()), data)
            }
        };
        Self { obj, pool }
    }
    fn page(&self, index: usize, limit: usize) -> Result<String> {
        if self.obj.is_null() {
            return Ok(String::new());
        }
        unsafe {
            let send: unsafe extern "C" fn(Ref, Ref) -> Ref =
                std::mem::transmute(objc_msgSend as *const ());
            let get_page: unsafe extern "C" fn(Ref, Ref, usize) -> Ref =
                std::mem::transmute(objc_msgSend as *const ());
            let length: unsafe extern "C" fn(Ref, Ref, usize) -> usize =
                std::mem::transmute(objc_msgSend as *const ());
            let page = get_page(self.obj, sel_registerName(c"pageAtIndex:".as_ptr()), index);
            if page.is_null() {
                return Err("PDF 텍스트 페이지를 열 수 없습니다.".into());
            }
            let text = send(page, sel_registerName(c"string".as_ptr()));
            if text.is_null() {
                return Ok(String::new());
            }
            let len = length(
                text,
                sel_registerName(c"lengthOfBytesUsingEncoding:".as_ptr()),
                4,
            );
            if len > limit {
                return Err("PDF text inspection budget exceeded".into());
            }
            let mut buffer = vec![0; len + 1];
            if !CFStringGetCString(
                text,
                buffer.as_mut_ptr().cast(),
                buffer.len() as isize,
                0x08000100,
            ) {
                return Err("PDF 텍스트를 읽을 수 없습니다.".into());
            }
            buffer.truncate(len);
            String::from_utf8(buffer).map_err(|_| "Invalid PDF page text".into())
        }
    }
}
impl Drop for TextDoc {
    fn drop(&mut self) {
        unsafe {
            if !self.obj.is_null() {
                let release: unsafe extern "C" fn(Ref, Ref) =
                    std::mem::transmute(objc_msgSend as *const ());
                release(self.obj, sel_registerName(c"release".as_ptr()));
            }
            objc_autoreleasePoolPop(self.pool);
        }
    }
}

pub(super) struct Pdf {
    doc: Owned,
    text: TextDoc,
    _provider: Owned,
    _data: Owned,
}
impl Pdf {
    pub fn new(bytes: &[u8]) -> Result<Self> {
        let data =
            Owned::new(unsafe { CFDataCreate(null(), bytes.as_ptr(), bytes.len() as isize) })?;
        let provider = Owned::new(unsafe { CGDataProviderCreateWithCFData(data.get()) })?;
        let doc = Owned::new(unsafe { CGPDFDocumentCreateWithProvider(provider.get()) })?;
        if unsafe { CGPDFDocumentIsEncrypted(doc.get()) } {
            return Err("암호화된 PDF는 확인할 수 없습니다.".into());
        }
        let text = TextDoc::new(data.get());
        Ok(Self {
            doc,
            text,
            _provider: provider,
            _data: data,
        })
    }
    pub fn len(&self) -> usize {
        unsafe { CGPDFDocumentGetNumberOfPages(self.doc.get()) }
    }
    pub fn text(&self, page: usize, limit: usize) -> Result<String> {
        self.text.page(page - 1, limit)
    }
    pub fn render(&self, page: usize, preview: bool) -> Result<(bool, Vec<u8>, bool)> {
        const CROP_BOX: i32 = 1;
        let page = unsafe { CGPDFDocumentGetPage(self.doc.get(), page) };
        if page.is_null() {
            return Err("PDF 페이지를 열 수 없습니다.".into());
        }
        let bounds = unsafe { CGPDFPageGetBoxRect(page, CROP_BOX) };
        let (w, h) = (bounds.size.width, bounds.size.height);
        if !w.is_finite()
            || !h.is_finite()
            || !(0.01..=100_000.0).contains(&w)
            || !(0.01..=100_000.0).contains(&h)
        {
            return Err("Invalid PDF page geometry".into());
        }
        let (w, h) = scaled(w, h, if preview { 1360.0 } else { 320.0 });
        let rgba = bitmap(w, h, |ctx, bounds| unsafe {
            let transform = CGPDFPageGetDrawingTransform(page, CROP_BOX, bounds, 0, true);
            CGContextConcatCTM(ctx, transform);
            CGContextDrawPDFPage(ctx, page);
        })?;
        let blank = rgba.chunks_exact(4).all(|pixel| pixel == &rgba[..4]);
        // Narrow edge marks against a nearly uniform border can be clipped text.
        // Prioritize these pages for review; full bleed is not a hard error.
        let border = rgba
            .chunks_exact(4)
            .enumerate()
            .filter(|(i, px)| {
                let (x, y) = (i % w, i / w);
                (x == 0 || y == 0 || x + 1 == w || y + 1 == h) && px[..3].iter().any(|&c| c < 175)
            })
            .count();
        let edge = !blank && border >= 2 && border < (w + h) / 4;
        Ok((
            blank,
            if preview {
                png(w, h, &rgba)
            } else {
                Vec::new()
            },
            edge,
        ))
    }
}
