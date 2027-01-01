//! Reads a video file, decodes it on the graphics card and brings it to the size of the screen. No sound: that part of the file is
//! never opened.
use super::gpu::Card;
use super::picture::fill;
use std::{mem::ManuallyDrop, ptr::null_mut, slice, sync::Arc, time::Duration};
use windows::{
    core::{Error, Interface, Result as Win, GUID, HSTRING},
    Win32::{
        Foundation::RECT,
        Graphics::{
            Direct3D11::*,
            Dxgi::{Common::*, DXGI_ERROR_UNSUPPORTED, DXGI_ERROR_WAS_STILL_DRAWING},
        },
        Media::MediaFoundation::*,
        System::Com::{CoTaskMemFree, StructuredStorage::PROPVARIANT},
    },
};

/// Media Foundation counts in 100 ns.
pub const SECOND: i64 = 10_000_000;
const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

/// Media Foundation runs while somebody has one of these.
pub struct Media;

impl Media {
    pub fn start() -> Win<Media> {
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE) }.map(|_| Media)
    }
}

impl Drop for Media {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
        }
    }
}

pub struct Frame {
    pub texture: ID3D11Texture2D,
    /// The decoder keeps all its pictures in one texture.
    pub slice: u32,
    /// When it is due. Counts on over the end of the file.
    pub at: i64,
    pub look: Look,
    /// Gives the place back to the decoder. None when the picture came through main memory.
    _sample: Option<IMFSample>,
}

/// What has to be known to show a picture in the right shape and the right colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// The part of the texture that is meant to be seen: x, y, width, height.
    pub seen: [u32; 4],
    /// The width and height of one pixel, for videos that are stretched.
    pub pixel: (u32, u32),
    /// How far to turn it to the right.
    pub turn: u32,
    pub colours: DXGI_COLOR_SPACE_TYPE,
}

impl Look {
    /// The size a person sees.
    pub fn size(&self) -> (u32, u32) {
        let [_, _, w, h] = self.seen;
        let w = (w as u64 * self.pixel.0 as u64 / self.pixel.1 as u64).max(1) as u32;
        if self.turn % 180 == 0 { (w, h) } else { (h, w) }
    }

    /// The part of the texture that fills this place without a bar, in its own pixels: x, y, width, height.
    pub fn cut(&self, to: (u32, u32)) -> [f32; 4] {
        let [x, y, w, h] = self.seen.map(|v| v as f32);
        let (seen_w, seen_h) = self.size();
        let scale = (to.0 as f32 / seen_w as f32).max(to.1 as f32 / seen_h as f32);
        // How much of the width and of the height a person sees.
        let (mut a, mut b) = (to.0 as f32 / scale / seen_w as f32, to.1 as f32 / scale / seen_h as f32);
        if self.turn % 180 != 0 {
            (a, b) = (b, a);
        }
        [x + w * (1.0 - a) / 2.0, y + h * (1.0 - b) / 2.0, w * a, h * b]
    }
}

pub struct Video {
    reader: IMFSourceReader,
    decoder: IMFTransform,
    card: Arc<Card>,
    kind: IMFMediaType,
    pub look: Look,
    /// Where pictures from main memory go when the graphics card cannot decode this kind of video.
    upload: Option<ID3D11Texture2D>,
    /// Added to the times in the file. Grows by the length of the film with each round.
    round: i64,
    /// Where the first picture stands in the file: known from the second round on, and not always 0.
    first: i64,
    end: i64,
    /// The next piece is the first one of a new round.
    again: bool,
    /// Pieces since the last start of the file.
    pieces: u32,
    /// A few pixels of the last picture. When they are there, the whole picture is.
    probe: Option<ID3D11Texture2D>,
    /// A piece was given after it.
    busy: bool,
    step: i64,
}

/// Two numbers in one, as Media Foundation likes it.
fn pair(kind: &IMFAttributes, key: &GUID) -> Option<(u32, u32)> {
    unsafe { kind.GetUINT64(key) }.ok().map(|v| ((v >> 32) as u32, v as u32)).filter(|v| v.0 > 0 && v.1 > 0)
}

unsafe fn decoder_for(kind: GUID) -> Win<IMFTransform> {
    let input = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: kind };
    let (mut list, mut count) = (null_mut(), 0);
    MFTEnumEx(MFT_CATEGORY_VIDEO_DECODER, MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER, Some(&input), None, &mut list, &mut count)?;
    let mut found = Err(Error::from_hresult(MF_E_TOPO_CODEC_NOT_FOUND));
    if !list.is_null() {
        for one in slice::from_raw_parts_mut(list, count as usize) {
            if let (Some(one), true) = (one.take(), found.is_err()) {
                found = one.ActivateObject::<IMFTransform>();
            }
        }
        CoTaskMemFree(Some(list as _));
    }
    found
}

impl Video {
    pub fn open(card: &Arc<Card>, file: &str) -> Win<Video> {
        unsafe {
            let mut settings = None;
            MFCreateAttributes(&mut settings, 1)?;
            let settings = settings.unwrap();
            settings.SetUINT32(&MF_READWRITE_DISABLE_CONVERTERS, 1)?;
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(file), &settings)?;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(VIDEO, true)?;
            let kind = reader.GetNativeMediaType(VIDEO, 0)?;
            reader.SetCurrentMediaType(VIDEO, None, &kind)?;
            let decoder = decoder_for(kind.GetGUID(&MF_MT_SUBTYPE)?)?;
            let (mut token, mut manager) = (0, None);
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.unwrap();
            // When the card or the decoder refuses, the processor does it.
            if manager.ResetDevice(&card.device, token).is_ok() {
                let _ = decoder.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, manager.as_raw() as usize);
            }
            // The first picture after 3 pieces of the file instead of 22, and so many fewer in the memory.
            if let Ok(a) = decoder.GetAttributes() {
                let _ = a.SetUINT32(&MF_LOW_LATENCY, 1);
            }
            // Our own drawing reads the pictures where the decoder puts them.
            if let Ok(a) = decoder.GetOutputStreamAttributes(0) {
                let _ = a.SetUINT32(&MF_SA_D3D11_BINDFLAGS, (D3D11_BIND_DECODER.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32);
            }
            decoder.SetInputType(0, &kind, 0)?;
            let step = pair(&kind.cast()?, &MF_MT_FRAME_RATE).map_or(SECOND / 30, |(n, d)| SECOND * d as i64 / n as i64).clamp(SECOND / 1000, SECOND);
            let look = Look { seen: [0, 0, 1, 1], pixel: (1, 1), turn: 0, colours: DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709 };
            let mut video = Video { reader, decoder, card: card.clone(), kind, look, upload: None, round: 0, first: 0, end: 0, again: false, pieces: 0, probe: None, busy: true, step };
            video.pick_output()?;
            video.decoder.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            video.decoder.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(video)
        }
    }

    /// The first picture to show: exactly the one at this place, although films can only begin at some of their pictures.
    pub fn start_at(&mut self, place: i64) -> Win<Frame> {
        if place > 0 {
            self.seek(place)?;
        }
        loop {
            let frame = self.next()?;
            if self.round > 0 || frame.at + self.step / 2 >= place {
                return Ok(frame);
            }
            // The driver keeps the pieces of all pictures it has not finished in the memory.
            std::thread::sleep(Duration::from_millis(3));
        }
    }

    /// The full picture before this place, at once. For looking around in a film.
    pub fn near(&mut self, place: i64) -> Win<Frame> {
        unsafe { self.decoder.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0)? };
        self.busy = true;
        self.seek(place)?;
        self.next()
    }

    /// Goes to the last full picture before this place.
    fn seek(&mut self, to: i64) -> Win<()> {
        self.pieces = 0;
        unsafe { self.reader.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(to)) }
    }

    /// How long the file is. Files that were made for streaming do not say it, so all their pieces are looked at once.
    pub fn length(&mut self) -> Win<i64> {
        unsafe {
            let said = self.reader.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION);
            let mut end = said.ok().and_then(|v| u64::try_from(&v).ok()).unwrap_or(0) as i64;
            if end == 0 {
                loop {
                    let (mut flags, mut sample) = (0, None);
                    let read = self.reader.ReadSample(VIDEO, 0, None, Some(&mut flags), None, Some(&mut sample));
                    if let Some(sample) = sample {
                        end = end.max(sample.GetSampleTime()? + sample.GetSampleDuration().unwrap_or(0));
                    } else if read.is_err() || flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                        break;
                    }
                }
                self.seek(0)?;
            }
            Ok(end)
        }
    }

    /// Where in the file a picture stands, from its `at`.
    pub fn place(&self, at: i64) -> i64 {
        let place = at - self.round;
        // The decoder has already begun with the next round, the picture is from the one before.
        if place >= self.first { place } else { place + self.end - self.first }
    }

    unsafe fn pick_output(&mut self) -> Win<()> {
        for n in 0.. {
            let kind = self.decoder.GetOutputAvailableType(0, n)?;
            let sub = kind.GetGUID(&MF_MT_SUBTYPE)?;
            if sub == MFVideoFormat_NV12 || sub == MFVideoFormat_P010 {
                self.decoder.SetOutputType(0, &kind, 0)?;
                self.look = look_of(&kind, &self.kind)?;
                (self.upload, self.probe) = (None, None);
                if self.decoder.GetOutputStreamInfo(0)?.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 == 0 {
                    let (w, h) = pair(&kind.cast()?, &MF_MT_FRAME_SIZE).unwrap_or((2, 2));
                    let format = if sub == MFVideoFormat_NV12 { DXGI_FORMAT_NV12 } else { DXGI_FORMAT_P010 };
                    self.upload = Some(self.card.texture((w + 1 & !1, h + 1 & !1), format, D3D11_BIND_SHADER_RESOURCE)?);
                }
                return Ok(());
            }
        }
        unreachable!()
    }

    /// The next picture, in the order in which they are seen. Never ends.
    pub fn next(&mut self) -> Win<Frame> {
        unsafe {
            loop {
                let mut out = [MFT_OUTPUT_DATA_BUFFER::default()];
                if self.upload.is_some() {
                    let need = self.decoder.GetOutputStreamInfo(0)?;
                    let sample = MFCreateSample()?;
                    sample.AddBuffer(&MFCreateAlignedMemoryBuffer(need.cbSize, need.cbAlignment.max(16) - 1)?)?;
                    out[0].pSample = ManuallyDrop::new(Some(sample));
                }
                let mut status = 0;
                let done = self.decoder.ProcessOutput(0, &mut out, &mut status);
                let [MFT_OUTPUT_DATA_BUFFER { pSample, pEvents, .. }] = out;
                let (sample, _) = (ManuallyDrop::into_inner(pSample), ManuallyDrop::into_inner(pEvents));
                match (done, sample) {
                    (Ok(()), Some(sample)) => return self.frame(sample),
                    (Ok(()), None) => {}
                    (Err(e), _) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => self.feed()?,
                    (Err(e), _) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => self.pick_output()?,
                    (Err(e), _) => return Err(e),
                }
            }
        }
    }

    unsafe fn frame(&mut self, sample: IMFSample) -> Win<Frame> {
        let at = sample.GetSampleTime()?;
        let buffer = sample.GetBufferByIndex(0)?;
        if let Ok(buffer) = buffer.cast::<IMFDXGIBuffer>() {
            let mut texture = null_mut();
            buffer.GetResource(&ID3D11Texture2D::IID, &mut texture)?;
            let (texture, slice) = (ID3D11Texture2D::from_raw(texture), buffer.GetSubresourceIndex()?);
            self.ask(&texture, slice)?;
            return Ok(Frame { texture, slice, at, look: self.look, _sample: Some(sample) });
        }
        let texture = self.upload.clone().ok_or_else(|| Error::from_hresult(MF_E_UNEXPECTED))?;
        let (mut data, mut length) = (null_mut(), 0);
        buffer.Lock(&mut data, None, Some(&mut length))?;
        let mut d = D3D11_TEXTURE2D_DESC::default();
        texture.GetDesc(&mut d);
        // Brightness first, then the colours at half the height.
        let line = length / (d.Height * 3 / 2);
        self.card.context.UpdateSubresource(&texture, 0, None, data as _, line, 0);
        buffer.Unlock()?;
        Ok(Frame { texture, slice: 0, at, look: self.look, _sample: None })
    }

    /// Has a few pixels of this picture copied.
    unsafe fn ask(&mut self, from: &ID3D11Texture2D, slice: u32) -> Win<()> {
        if self.probe.is_none() {
            let mut d = D3D11_TEXTURE2D_DESC::default();
            from.GetDesc(&mut d);
            d = D3D11_TEXTURE2D_DESC { Width: 2, Height: 2, ArraySize: 1, Usage: D3D11_USAGE_STAGING, BindFlags: 0, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, MiscFlags: 0, ..d };
            self.card.device.CreateTexture2D(&d, None, Some(&mut self.probe))?;
        }
        if let Some(probe) = &self.probe {
            self.card.context.CopySubresourceRegion(probe, 0, 0, 0, 0, from, slice, Some(&D3D11_BOX { right: 2, bottom: 2, back: 1, ..Default::default() }));
        }
        self.busy = false;
        Ok(())
    }

    /// Waits until the card is done with the last picture. Otherwise its driver makes another 12 MB for each piece that has to wait, and
    /// keeps them.
    unsafe fn breathe(&mut self) {
        match &self.probe {
            Some(probe) if !self.busy => {
                for _ in 0..50 {
                    let mut there = D3D11_MAPPED_SUBRESOURCE::default();
                    match self.card.context.Map(probe, 0, D3D11_MAP_READ, D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32, Some(&mut there)) {
                        Err(e) if e.code() == DXGI_ERROR_WAS_STILL_DRAWING => std::thread::sleep(Duration::from_millis(1)),
                        done => {
                            if done.is_ok() {
                                self.card.context.Unmap(probe, 0);
                            }
                            break;
                        }
                    }
                }
            }
            // The first pieces give no picture that could be asked.
            _ if self.pieces > 0 => std::thread::sleep(Duration::from_millis(10)),
            _ => {}
        }
        self.busy = true;
    }

    /// Gives the decoder the next piece of the file. After the last one comes the first again, so the decoder never notices the end
    /// and there is no gap.
    unsafe fn feed(&mut self) -> Win<()> {
        loop {
            let (mut flags, mut sample) = (0, None);
            let read = self.reader.ReadSample(VIDEO, 0, None, Some(&mut flags), None, Some(&mut sample));
            if let (Ok(()), Some(sample)) = (&read, sample) {
                let at = sample.GetSampleTime()?;
                if std::mem::take(&mut self.again) {
                    (self.first, self.round) = (at, self.round + self.end - at);
                }
                self.end = self.end.max(at + sample.GetSampleDuration().unwrap_or(0).max(self.step / 2));
                self.pieces += 1;
                sample.SetSampleTime(at + self.round)?;
                let _ = sample.DeleteItem(&MFSampleExtension_Discontinuity);
                self.breathe();
                return self.decoder.ProcessInput(0, &sample, 0);
            }
            if read.is_err() || flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                // A damaged file also starts again where it breaks off. One without any picture does not.
                if self.pieces == 0 {
                    return Err(read.err().unwrap_or_else(|| Error::from_hresult(MF_E_INVALID_STREAM_DATA)));
                }
                self.again = true;
                self.seek(0)?;
            }
        }
    }
}

/// Shape and colours. What the file does not say is taken as browsers do: small videos are BT.601, all others BT.709.
unsafe fn look_of(out: &IMFMediaType, file: &IMFMediaType) -> Win<Look> {
    let (out, file): (IMFAttributes, IMFAttributes) = (out.cast()?, file.cast()?);
    let (w, h) = pair(&out, &MF_MT_FRAME_SIZE).ok_or_else(|| Error::from_hresult(MF_E_INVALIDMEDIATYPE))?;
    let mut area = [0u8; size_of::<MFVideoArea>()];
    let area = out.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, &mut area, None).map(|_| (area.as_ptr() as *const MFVideoArea).read_unaligned());
    let seen = area.map(|a| [a.OffsetX.value as u32, a.OffsetY.value as u32, a.Area.cx as u32, a.Area.cy as u32]);
    let seen = seen.ok().filter(|[x, y, cw, ch]| *cw > 1 && *ch > 1 && x + cw <= w && y + ch <= h).unwrap_or([0, 0, w, h]);
    let say = |key: &GUID| [&out, &file].iter().find_map(|a| a.GetUINT32(key).ok().filter(|v| *v != 0)).unwrap_or(0) as i32;
    let full = say(&MF_MT_VIDEO_NOMINAL_RANGE) == MFNominalRange_0_255.0;
    let curve = MFVideoTransferFunction(say(&MF_MT_TRANSFER_FUNCTION));
    let matrix = MFVideoTransferMatrix(say(&MF_MT_YUV_MATRIX));
    // Of a WebM Windows only says the curve and the main colours.
    let wide = [MFVideoTransferMatrix_BT2020_10, MFVideoTransferMatrix_BT2020_12].contains(&matrix) || matrix == MFVideoTransferMatrix_Unknown && say(&MF_MT_VIDEO_PRIMARIES) == MFVideoPrimaries_BT2020.0;
    let new = matrix == MFVideoTransferMatrix_BT709 || matrix == MFVideoTransferMatrix_Unknown && file.GetUINT32(&MF_MT_VIDEO_PRIMARIES).is_ok_and(|p| p as i32 == MFVideoPrimaries_BT709.0);
    let old = matrix == MFVideoTransferMatrix_BT601 || (!new && seen[2].min(seen[3]) < 720);
    let colours = match (wide, old, full) {
        (true, ..) if curve == MFVideoTransFunc_2084 => DXGI_COLOR_SPACE_YCBCR_STUDIO_G2084_LEFT_P2020,
        (true, ..) if curve == MFVideoTransFunc_HLG => DXGI_COLOR_SPACE_YCBCR_STUDIO_GHLG_TOPLEFT_P2020,
        (true, _, true) => DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P2020,
        (true, _, false) => DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P2020,
        (_, true, true) => DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P601,
        (_, true, false) => DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P601,
        (_, false, true) => DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P709,
        (_, false, false) => DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
    };
    Ok(Look { seen, pixel: pair(&file, &MF_MT_PIXEL_ASPECT_RATIO).unwrap_or((1, 1)), turn: file.GetUINT32(&MF_MT_VIDEO_ROTATION).unwrap_or(0) % 360, colours })
}

/// Scales a picture of the video and turns its colours into those of the screen. The graphics card has a part of its own for this.
pub struct Fit {
    video: ID3D11VideoDevice,
    context: ID3D11VideoContext,
    list: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
}

impl Fit {
    /// Fills `to` completely, the middle of the video stays in the middle.
    pub fn new(card: &Card, from: &Frame, to: (u32, u32)) -> Win<Fit> {
        let look = &from.look;
        // Films with more light than the screen has would look pale: Intel's cards leave that light as it is stored.
        if [DXGI_COLOR_SPACE_YCBCR_STUDIO_G2084_LEFT_P2020, DXGI_COLOR_SPACE_YCBCR_STUDIO_GHLG_TOPLEFT_P2020].contains(&look.colours) {
            return Err(Error::from_hresult(DXGI_ERROR_UNSUPPORTED));
        }
        unsafe {
            let video: ID3D11VideoDevice = card.device.cast()?;
            let context: ID3D11VideoContext = card.context.cast()?;
            let mut d = D3D11_TEXTURE2D_DESC::default();
            from.texture.GetDesc(&mut d);
            let rate = DXGI_RATIONAL { Numerator: 60, Denominator: 1 };
            let content = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                InputFrameRate: rate,
                InputWidth: d.Width,
                InputHeight: d.Height,
                OutputFrameRate: rate,
                OutputWidth: to.0,
                OutputHeight: to.1,
                Usage: D3D11_VIDEO_USAGE_OPTIMAL_QUALITY,
            };
            let list = video.CreateVideoProcessorEnumerator(&content)?;
            let processor = video.CreateVideoProcessor(&list, 0)?;
            // The shape of the video as a person sees it decides what is cut off. Then back to the pixels of the file.
            let [sx, sy, sw, sh] = look.seen;
            let lying = look.turn % 180 != 0;
            let place = if lying { (to.1, to.0) } else { to };
            let stretched = (sw * look.pixel.0 / look.pixel.1).max(2);
            let [x, y, w, h] = fill((stretched, sh), place);
            let back = |v: u32| (v as u64 * sw as u64 / stretched as u64) as u32 & !1;
            let cut = RECT { left: (sx + back(x)) as i32, top: (sy + y) as i32, right: (sx + back(x) + back(w).max(2)) as i32, bottom: (sy + y + h) as i32 };
            context.VideoProcessorSetStreamSourceRect(&processor, 0, true, Some(&cut));
            context.VideoProcessorSetStreamFrameFormat(&processor, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
            // No "improvements" by the driver.
            context.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            if look.turn != 0 {
                context.VideoProcessorSetStreamRotation(&processor, 0, true, D3D11_VIDEO_PROCESSOR_ROTATION((look.turn / 90) as i32));
            }
            if let Ok(new) = context.cast::<ID3D11VideoContext1>() {
                new.VideoProcessorSetStreamColorSpace1(&processor, 0, look.colours);
                new.VideoProcessorSetOutputColorSpace1(&processor, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
            }
            let fit = Fit { video, context, list, processor };
            // Some cards take no picture that the processor has decoded. It is better to know that now, then our own drawing does it.
            fit.picture(from)?;
            Ok(fit)
        }
    }

    unsafe fn picture(&self, from: &Frame) -> Win<Option<ID3D11VideoProcessorInputView>> {
        let mut kind = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC { ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D, ..Default::default() };
        kind.Anonymous.Texture2D.ArraySlice = from.slice;
        let mut picture = None;
        self.video.CreateVideoProcessorInputView(&from.texture, &self.list, &kind, Some(&mut picture))?;
        Ok(picture)
    }

    pub fn draw(&self, from: &Frame, to: &ID3D11Texture2D) -> Win<()> {
        unsafe {
            let mut out = None;
            let kind = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC { ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D, ..Default::default() };
            self.video.CreateVideoProcessorOutputView(to, &self.list, &kind, Some(&mut out))?;
            let mut streams = [D3D11_VIDEO_PROCESSOR_STREAM { Enable: true.into(), pInputSurface: ManuallyDrop::new(self.picture(from)?), ..Default::default() }];
            let done = self.context.VideoProcessorBlt(&self.processor, out.as_ref(), 0, &streams);
            ManuallyDrop::drop(&mut streams[0].pInputSurface);
            done
        }
    }
}
