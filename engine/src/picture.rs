//! Pictures in main memory. Windows reads, scales, turns and saves them (WIC).
use super::Res;
use std::path::Path;
use windows::{
    core::{w, Interface, Result as Win, GUID, HSTRING},
    Win32::{
        Foundation::{GENERIC_READ, GENERIC_WRITE, WINCODEC_ERR_IMAGESIZEOUTOFRANGE},
        Graphics::Imaging::*,
        System::Com::{StructuredStorage::PROPVARIANT, *},
    },
};

/// Blue, green, red and one more byte for each pixel, from the top left.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

/// Every thread that uses Windows' own objects says so once.
pub fn com() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

pub fn factory() -> Win<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

/// The middle part of a picture that fills this place without a bar: x, y, width, height.
pub fn fill((w, h): (u32, u32), (to_w, to_h): (u32, u32)) -> [u32; 4] {
    let (wide, tall) = (w as u64 * to_h as u64, h as u64 * to_w as u64);
    // Even numbers: the colours of a video have half its size.
    let even = |v: u64, most: u32| ((v + 1) as u32 & !1).clamp(2.min(most), most);
    let (cw, ch) = if wide > tall { (even(tall / to_h as u64, w), h) } else { (w, even(wide / to_w as u64, h)) };
    [(w - cw) / 2 & !1, (h - ch) / 2 & !1, cw, ch]
}

impl Picture {
    /// As a JPG or a PNG, by the name.
    pub fn save(&self, to: &Path) -> Res<()> {
        let png = to.extension().is_some_and(|e| e.eq_ignore_ascii_case("png"));
        self.write(to, if png { &GUID_ContainerFormatPng } else { &GUID_ContainerFormatJpeg }).map_err(|e| format!("The picture could not be saved: {}", e.message()))
    }

    fn write(&self, to: &Path, kind: &GUID) -> Win<()> {
        unsafe {
            let f = factory()?;
            let from = f.CreateBitmapFromMemory(self.w, self.h, &GUID_WICPixelFormat32bppBGR, self.w * 4, &self.px)?;
            let file = f.CreateStream()?;
            file.InitializeFromFilename(&HSTRING::from(to), GENERIC_WRITE.0)?;
            let encoder = f.CreateEncoder(kind, std::ptr::null())?;
            encoder.Initialize(&file, WICBitmapEncoderNoCache)?;
            let mut page = None;
            encoder.CreateNewFrame(&mut page, std::ptr::null_mut())?;
            let page = page.unwrap();
            page.Initialize(None)?;
            page.WriteSource(&from.cast::<IWICBitmapSource>()?, std::ptr::null())?;
            page.Commit()?;
            encoder.Commit()
        }
    }
}

/// How large a picture is wanted.
#[derive(Clone, Copy)]
pub enum Want {
    /// Exactly so large. What does not fit is cut off on both sides.
    Fill(u32, u32),
    /// The whole picture, no longer side above this.
    Longest(u32),
}

impl Want {
    /// The size of the whole picture, and the part of it that is kept.
    pub fn of(self, (w, h): (u32, u32)) -> ((u32, u32), [u32; 4]) {
        let (w, h) = (w.max(1) as f64, h.max(1) as f64);
        match self {
            Want::Fill(tw, th) => {
                let scale = (tw as f64 / w).max(th as f64 / h);
                let (fw, fh) = (((w * scale).round() as u32).max(tw), ((h * scale).round() as u32).max(th));
                ((fw, fh), [(fw - tw) / 2, (fh - th) / 2, tw, th])
            }
            Want::Longest(most) => {
                let scale = (most as f64 / w.max(h)).min(1.0);
                let (fw, fh) = (((w * scale).round() as u32).max(1), ((h * scale).round() as u32).max(1));
                ((fw, fh), [0, 0, fw, fh])
            }
        }
    }
}

/// How the camera was held (EXIF 1 to 8), as what has to be done with the picture.
fn turn_of(page: &IWICBitmapFrameDecode) -> WICBitmapTransformOptions {
    let how = unsafe {
        page.GetMetadataQueryReader().and_then(|r| {
            let mut v = PROPVARIANT::default();
            r.GetMetadataByName(w!("System.Photo.Orientation"), &mut v)?;
            u16::try_from(&v)
        })
    };
    match how.unwrap_or(1) {
        2 => WICBitmapTransformFlipHorizontal,
        3 => WICBitmapTransformRotate180,
        4 => WICBitmapTransformFlipVertical,
        5 => WICBitmapTransformOptions(WICBitmapTransformRotate270.0 | WICBitmapTransformFlipHorizontal.0),
        6 => WICBitmapTransformRotate90,
        7 => WICBitmapTransformOptions(WICBitmapTransformRotate90.0 | WICBitmapTransformFlipHorizontal.0),
        8 => WICBitmapTransformRotate270,
        _ => WICBitmapTransformRotate0,
    }
}

/// The colours of the file, when it says that they are not the usual ones (sRGB).
fn profile_of(f: &IWICImagingFactory, page: &IWICBitmapFrameDecode) -> Option<IWICColorContext> {
    unsafe {
        let mut all = [Some(f.CreateColorContext().ok()?)];
        let mut count = 0;
        page.GetColorContexts(&mut all, &mut count).ok()?;
        let one = all[0].take().filter(|_| count > 0)?;
        let usual = one.GetType().ok()? == WICColorContextExifColorSpace && one.GetExifColorSpace().ok()? != 2;
        (!usual).then_some(one)
    }
}

/// Larger ones are refused: they take minutes, and some are only made to stop programs. The largest cameras of phones make half of it.
const MOST: u64 = 400_000_000;
/// Enough of a picture to see how sharp it is, in each direction.
const PART: u32 = 8192;

/// A picture file as a person sees it: turned the way the camera was held, in the colours of the screen, cut and scaled. Also says how
/// large it really is.
pub fn load(file: &Path, want: Want) -> Win<(Picture, (u32, u32))> {
    unsafe {
        let f = factory()?;
        let page = f.CreateDecoderFromFilename(&HSTRING::from(file), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let turn = turn_of(&page);
        let lying = turn.0 & 1 == 1;
        let (mut w, mut h) = (0, 0);
        page.GetSize(&mut w, &mut h)?;
        if w as u64 * h as u64 > MOST {
            return Err(WINCODEC_ERR_IMAGESIZEOUTOFRANGE.into());
        }
        let real = if lying { (h, w) } else { (w, h) };
        let (full, [x, y, cw, ch]) = want.of(real);
        let plain = |from: &IWICBitmapSource| {
            let c = f.CreateFormatConverter()?;
            c.Initialize(from, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            c.cast::<IWICBitmapSource>()
        };
        let scaler = f.CreateBitmapScaler()?;
        let (sw, sh) = if lying { (full.1, full.0) } else { full };
        scaler.Initialize(&plain(&page.cast()?)?, sw, sh, WICBitmapInterpolationModeHighQualityCubic)?;
        let mut picture: IWICBitmapSource = scaler.cast()?;
        if let Some(from) = profile_of(&f, &page) {
            let to = f.CreateColorContext()?;
            to.InitializeFromExifColorSpace(1)?;
            let other = f.CreateColorTransformer()?;
            // A broken profile is no reason to show nothing.
            if other.Initialize(&picture, &from, &to, &GUID_WICPixelFormat32bppBGRA).is_ok() {
                picture = other.cast()?;
            }
        }
        let [x, y, w, h] = if lying { [y, x, ch, cw] } else { [x, y, cw, ch] }.map(|v| v as i32);
        let cut = f.CreateBitmapClipper()?;
        cut.Initialize(&picture, &WICRect { X: x, Y: y, Width: w, Height: h })?;
        picture = cut.cast()?;
        if turn != WICBitmapTransformRotate0 {
            // Turning reads the columns, so what is shown has to be there completely.
            let whole = f.CreateBitmapFromSource(&picture, WICBitmapCacheOnLoad)?;
            let turner = f.CreateBitmapFlipRotator()?;
            turner.Initialize(&whole, turn)?;
            picture = turner.cast()?;
        }
        let mut px = vec![0u8; (cw * ch * 4) as usize];
        picture.CopyPixels(std::ptr::null(), cw * 4, &mut px)?;
        // What is transparent becomes black.
        for p in px.chunks_exact_mut(4).filter(|p| p[3] < 255) {
            let a = p[3] as u32;
            (0..3).for_each(|n| p[n] = (p[n] as u32 * a / 255) as u8);
            p[3] = 255;
        }
        Ok((Picture { w: cw, h: ch, px }, real))
    }
}

/// Only the brightness, as large as it is stored in the file, of a very large one only the middle: bytes, width and height.
pub fn grey(file: &Path) -> Win<(Vec<u8>, usize, usize)> {
    unsafe {
        let f = factory()?;
        let page = f.CreateDecoderFromFilename(&HSTRING::from(file), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let c = f.CreateFormatConverter()?;
        c.Initialize(&page, &GUID_WICPixelFormat8bppGray, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let (mut w, mut h) = (0, 0);
        c.GetSize(&mut w, &mut h)?;
        let (pw, ph) = (w.min(PART), h.min(PART));
        let mut px = vec![0u8; pw as usize * ph as usize];
        c.CopyPixels(&WICRect { X: ((w - pw) / 2) as i32, Y: ((h - ph) / 2) as i32, Width: pw as i32, Height: ph as i32 }, pw, &mut px)?;
        Ok((px, pw as usize, ph as usize))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A BMP with one bit for each pixel, black. Only eight pixels in the middle line are white, those in the byte `light`.
    fn bitmap(name: &str, w: u32, h: u32, light: u32) -> std::path::PathBuf {
        use std::io::{Seek, SeekFrom::Start, Write};
        let line = w.div_ceil(32) * 4;
        let mut head = [0u8; 62];
        head[..2].copy_from_slice(b"BM");
        for (at, v) in [(2, 62 + line * h), (10, 62), (14, 40), (18, w), (22, h), (26, 1 | 1 << 16), (46, 2), (58, 0xff_ffff)] {
            head[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
        let path = std::env::temp_dir().join(format!("drift-{}-{name}.bmp", std::process::id()));
        let mut file = std::fs::File::create(&path).unwrap();
        file.write_all(&head).unwrap();
        file.set_len((62 + line * h) as u64).unwrap();
        file.seek(Start((62 + line * (h / 2) + light) as u64)).unwrap();
        file.write_all(&[0xff]).unwrap();
        path
    }

    #[test]
    fn a_giant_picture_is_refused_before_it_takes_any_memory() {
        com();
        let file = bitmap("giant", 21_000, 20_000, 0);
        let why = load(&file, Want::Fill(2560, 1440)).map(|_| ()).unwrap_err();
        std::fs::remove_file(&file).unwrap();
        assert_eq!(why.code(), WINCODEC_ERR_IMAGESIZEOUTOFRANGE);
        assert!(super::super::player::plain(&why).contains("too large"));
    }

    #[test]
    fn of_a_very_large_picture_only_the_middle_is_looked_at() {
        com();
        // 10000 wide: the byte 625 of the middle line is the pixels 5000 to 5007.
        let file = bitmap("large", 10_000, 9000, 625);
        let (px, w, h) = grey(&file).unwrap();
        let small = load(&file, Want::Longest(1000)).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert_eq!((w, h, px.len()), (8192, 8192, 8192 * 8192));
        let white: Vec<usize> = px.iter().enumerate().filter(|p| *p.1 == 255).map(|p| p.0).collect();
        assert_eq!(white.len(), 8);
        assert_eq!((white[0] % w, white[0] / w), (5000 - 904, 4499 - 404), "a BMP starts at the bottom");
        assert_eq!((small.1, small.0.w, small.0.h), ((10_000, 9000), 1000, 900));
    }
}
