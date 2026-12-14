//! Rust implementation of OpenUU's window → SCStream → low-delay VideoToolbox pipeline.
//! MIT © 2026 onekb. See vendor/OpenUU-LICENSE.txt. No CPU readback or JPEG intermediate.
use crate::{apple::*, invalid, wire::*};
use objc2::{class, msg_send};
use objc2_core_media::{CMTime, CMTimeFlags};
use std::{
    io,
    ptr::null_mut as null,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering::*},
        Arc,
    },
};
pub const NV12: u32 = u32::from_be_bytes(*b"420f");
const HEVC: u32 = u32::from_be_bytes(*b"hvc1");
pub const AVC: u32 = u32::from_be_bytes(*b"avc1");
pub fn time(v: i64, scale: i32) -> CMTime {
    CMTime {
        value: v,
        timescale: scale,
        flags: CMTimeFlags(1),
        epoch: 0,
    }
}
const NONE: CMTime = CMTime {
    value: 0,
    timescale: 0,
    flags: CMTimeFlags(0),
    epoch: 0,
};
#[repr(C, packed(4))]
struct Timing {
    duration: CMTime,
    pts: CMTime,
    dts: CMTime,
}
type Encoded = unsafe extern "C" fn(Ptr, Ptr, i32, u32, Ptr);
type Decoded = unsafe extern "C" fn(Ptr, Ptr, i32, u32, Ptr, CMTime, CMTime);
#[repr(C)]
struct DecodeHandler {
    callback: Decoded,
    ctx: Ptr,
}
#[link(name = "VideoToolbox", kind = "framework")]
extern "C" {
    fn VTCompressionSessionCreate(
        allocator: Ptr,
        w: i32,
        h: i32,
        codec: u32,
        spec: Ptr,
        src: Ptr,
        alloc: Ptr,
        cb: Encoded,
        ctx: Ptr,
        session: *mut Ptr,
    ) -> i32;
    fn VTCompressionSessionPrepareToEncodeFrames(session: Ptr) -> i32;
    fn VTCompressionSessionEncodeFrame(
        session: Ptr,
        image: Ptr,
        ts: CMTime,
        dur: CMTime,
        props: Ptr,
        ctx: Ptr,
        flags: *mut u32,
    ) -> i32;
    fn VTCompressionSessionCompleteFrames(session: Ptr, until: CMTime) -> i32;
    fn VTCompressionSessionInvalidate(session: Ptr);
    fn VTSessionSetProperty(session: Ptr, key: Ptr, value: Ptr) -> i32;
    fn VTSessionCopyProperty(session: Ptr, key: Ptr, allocator: Ptr, value: *mut Ptr) -> i32;
    static kVTCompressionPropertyKey_RealTime: Ptr;
    static kVTCompressionPropertyKey_AllowFrameReordering: Ptr;
    static kVTCompressionPropertyKey_ExpectedFrameRate: Ptr;
    static kVTCompressionPropertyKey_AverageBitRate: Ptr;
    static kVTCompressionPropertyKey_MaxKeyFrameInterval: Ptr;
    static kVTCompressionPropertyKey_ProfileLevel: Ptr;
    static kVTProfileLevel_HEVC_Main_AutoLevel: Ptr;
    static kVTProfileLevel_H264_High_AutoLevel: Ptr;
    static kVTCompressionPropertyKey_UsingHardwareAcceleratedVideoEncoder: Ptr;
    static kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder: Ptr;
    static kVTEncodeFrameOptionKey_ForceKeyFrame: Ptr;
    static kVTVideoDecoderSpecification_RequireHardwareAcceleratedVideoDecoder: Ptr;
    static kVTDecompressionPropertyKey_UsingHardwareAcceleratedVideoDecoder: Ptr;
    static kVTDecompressionPropertyKey_RealTime: Ptr;
    fn VTDecompressionSessionCreate(
        allocator: Ptr,
        desc: Ptr,
        spec: Ptr,
        attrs: Ptr,
        cb: *const DecodeHandler,
        session: *mut Ptr,
    ) -> i32;
    fn VTDecompressionSessionDecodeFrame(
        session: Ptr,
        sample: Ptr,
        flags: u32,
        ctx: Ptr,
        info: *mut u32,
    ) -> i32;
    fn VTDecompressionSessionWaitForAsynchronousFrames(session: Ptr) -> i32;
    fn VTDecompressionSessionInvalidate(session: Ptr);
}
#[link(name = "CoreVideo", kind = "framework")]
extern "C" {
    pub fn CVPixelBufferGetWidth(pb: Ptr) -> usize;
    pub fn CVPixelBufferGetHeight(pb: Ptr) -> usize;
}
#[link(name = "CoreMedia", kind = "framework")]
extern "C" {
    pub fn CMSampleBufferGetImageBuffer(sample: Ptr) -> Ptr;
    pub fn CMSampleBufferGetFormatDescription(sample: Ptr) -> Ptr;
    pub fn CMSampleBufferGetDataBuffer(sample: Ptr) -> Ptr;
    pub fn CMSampleBufferGetNumSamples(sample: Ptr) -> isize;
    pub fn CMSampleBufferGetSampleAttachmentsArray(sample: Ptr, create: u8) -> Ptr;
    pub fn CMBlockBufferGetDataLength(buffer: Ptr) -> usize;
    pub fn CMBlockBufferCopyDataBytes(buffer: Ptr, offset: usize, len: usize, dest: Ptr) -> i32;
    fn CMBlockBufferCreateWithMemoryBlock(
        a: Ptr,
        mem: Ptr,
        len: usize,
        ba: Ptr,
        src: Ptr,
        off: usize,
        size: usize,
        flags: u32,
        buf: *mut Ptr,
    ) -> i32;
    fn CMBlockBufferReplaceDataBytes(bytes: Ptr, b: Ptr, off: usize, n: usize) -> i32;
    fn CMVideoFormatDescriptionGetHEVCParameterSetAtIndex(
        desc: Ptr,
        idx: usize,
        ptr: *mut *const u8,
        len: *mut usize,
        num: *mut usize,
        nal: *mut i32,
    ) -> i32;
    fn CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
        desc: Ptr,
        idx: usize,
        ptr: *mut *const u8,
        len: *mut usize,
        num: *mut usize,
        nal: *mut i32,
    ) -> i32;
    fn CMVideoFormatDescriptionCreateFromHEVCParameterSets(
        a: Ptr,
        n: usize,
        params: *const *const u8,
        lens: *const usize,
        nal: i32,
        ext: Ptr,
        f: *mut Ptr,
    ) -> i32;
    fn CMVideoFormatDescriptionCreateFromH264ParameterSets(
        a: Ptr,
        n: usize,
        params: *const *const u8,
        lens: *const usize,
        nal: i32,
        f: *mut Ptr,
    ) -> i32;
    fn CMVideoFormatDescriptionCreateForImageBuffer(a: Ptr, image: Ptr, fmt: *mut Ptr) -> i32;
    fn CMSampleBufferCreateReady(
        a: Ptr,
        b: Ptr,
        f: Ptr,
        count: isize,
        nt: isize,
        t: *const Timing,
        ns: isize,
        s: *const usize,
        sample: *mut Ptr,
    ) -> i32;
    fn CMSampleBufferCreateReadyWithImageBuffer(
        a: Ptr,
        img: Ptr,
        fmt: Ptr,
        t: *const Timing,
        sample: *mut Ptr,
    ) -> i32;
    static kCMSampleAttachmentKey_NotSync: Ptr;
    static kCMSampleAttachmentKey_DisplayImmediately: Ptr;
    fn CMClockGetHostTimeClock() -> Ptr;
    fn CMClockGetTime(clock: Ptr) -> CMTime;
}
fn check(rc: i32, what: &str) -> io::Result<()> {
    if rc != 0 {
        Err(invalid(&format!("{what} · {rc}")))
    } else {
        Ok(())
    }
}
unsafe fn truth(key: Ptr) -> Owned {
    let dict: R = msg_send![class!(NSDictionary),dictionaryWithObject:kCFBooleanTrue.cast::<O>(), forKey:key.cast::<O>()];
    Owned(CFRetain((&*dict as *const O).cast_mut().cast()))
}
unsafe fn integer(session: Ptr, key: Ptr, n: i32) -> i32 {
    let num: R = msg_send![class!(NSNumber),numberWithInt:n];
    VTSessionSetProperty(session, key, (&*num as *const O).cast_mut().cast())
}
unsafe fn is_hw(session: Ptr, key: Ptr) -> bool {
    let mut value = null();
    if VTSessionCopyProperty(session, key, null(), &mut value) != 0 || value.is_null() {
        return false;
    }
    let hardware = value == kCFBooleanTrue;
    CFRelease(value);
    hardware
}
unsafe fn attachments(sample: Ptr) -> Ptr {
    let array = CMSampleBufferGetSampleAttachmentsArray(sample, 1);
    if array.is_null() || CFArrayGetCount(array) == 0 {
        null()
    } else {
        CFArrayGetValueAtIndex(array, 0)
    }
}
#[derive(Default)]
pub struct Counters {
    pub encoded: AtomicU64,
    pub dropped: AtomicU64,
    pub first: AtomicU64,
    pub total_latency: AtomicU64,
    pub refresh: AtomicBool,
    pub bad: AtomicBool,
    pub backlog: AtomicBool,
}
struct Output {
    hevc: bool,
    tx: Out,
    stats: Arc<Counters>,
}
unsafe extern "C" fn encoded(ctx: Ptr, sent: Ptr, rc: i32, _: u32, sample: Ptr) {
    let out = &*ctx.cast::<Output>();
    if rc != 0 || sample.is_null() {
        out.stats.refresh.store(true, Release);
        return;
    }
    let a = attachments(sample);
    let key =
        a.is_null() || CFDictionaryGetValue(a, kCMSampleAttachmentKey_NotSync) != kCFBooleanTrue;
    if out.stats.backlog.load(Acquire) && !key {
        out.stats.refresh.store(true, Release);
        out.stats.dropped.fetch_add(1, Relaxed);
        return;
    }
    let buf = CMSampleBufferGetDataBuffer(sample);
    if buf.is_null() {
        return;
    }
    let len = CMBlockBufferGetDataLength(buf);
    if len == 0 || len > 10 * 1024 * 1024 {
        out.stats.refresh.store(true, Release);
        return;
    }
    let mut bytes = Vec::with_capacity(len + 192);
    if key {
        let desc = CMSampleBufferGetFormatDescription(sample);
        if desc.is_null() {
            return;
        }
        let get = if out.hevc {
            CMVideoFormatDescriptionGetHEVCParameterSetAtIndex
        } else {
            CMVideoFormatDescriptionGetH264ParameterSetAtIndex
        };
        let count = if out.hevc { 3 } else { 2 };
        bytes.push(count);
        for i in 0..count {
            let mut size = 0;
            let mut data = std::ptr::null();
            if get(desc, i as usize, &mut data, &mut size, null(), null()) != 0
                || data.is_null()
                || size == 0
                || size > 65535
            {
                out.stats.refresh.store(true, Release);
                return;
            }
            bytes.extend_from_slice(&(size as u16).to_be_bytes());
            bytes.extend_from_slice(std::slice::from_raw_parts(data, size));
        }
    }
    let start = bytes.len();
    bytes.resize(start + len, 0);
    if CMBlockBufferCopyDataBytes(buf, 0, len, bytes.as_mut_ptr().add(start).cast()) != 0 {
        out.stats.refresh.store(true, Release);
        return;
    }
    if out
        .tx
        .try_packet(Packet(if key { KEY } else { FRAME }, bytes))
        .is_err()
    {
        out.stats.backlog.store(true, Release);
        out.stats.refresh.store(true, Release);
        out.stats.dropped.fetch_add(1, Relaxed);
    } else {
        if key {
            out.stats.backlog.store(false, Release)
        }
        out.stats.encoded.fetch_add(1, Relaxed);
        let dt = crate::now_us().saturating_sub(sent as u64);
        out.stats.total_latency.fetch_add(dt, Relaxed);
        let _ = out.stats.first.compare_exchange(0, dt, Relaxed, Relaxed);
    }
}
pub struct Encoder {
    session: Owned,
    force: Owned,
    output: Box<Output>,
    pub hardware: bool,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}
// The encoder is not used concurrently. A serialized output queue owns all frame operations.
// VT owns its callback until invalidate has finished, and callback state is thread-safe.
unsafe impl Send for Encoder {}
impl Encoder {
    pub fn new(
        w: u32,
        h: u32,
        fps: u32,
        bps: i32,
        tx: Out,
        stats: Arc<Counters>,
    ) -> io::Result<Self> {
        Self::create(w, h, fps, bps, tx, stats, false)
    }

    /// Constrain the output for receivers that only accept Annex B H.264.
    #[cfg(feature = "orca")]
    pub fn h264(
        w: u32,
        h: u32,
        fps: u32,
        bps: i32,
        tx: Out,
        stats: Arc<Counters>,
    ) -> io::Result<Self> {
        Self::create(w, h, fps, bps, tx, stats, true)
    }

    fn create(
        w: u32,
        h: u32,
        fps: u32,
        bps: i32,
        tx: Out,
        stats: Arc<Counters>,
        avc_only: bool,
    ) -> io::Result<Self> {
        unsafe {
            if !(2..=4096).contains(&w) || !(2..=4096).contains(&h) || !(1..=60).contains(&fps) {
                return Err(invalid("Размер видео вне диапазона"));
            }
            let spec = truth(kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder);
            let mut output = Box::new(Output {
                hevc: true,
                tx,
                stats,
            });
            let mut session = null();
            for codec in [HEVC, AVC] {
                if avc_only && codec != AVC {
                    continue;
                }
                output.hevc = codec == HEVC;
                let rc = VTCompressionSessionCreate(
                    null(),
                    w as i32,
                    h as i32,
                    codec,
                    spec.0,
                    null(),
                    null(),
                    encoded,
                    (&mut *output as *mut Output).cast(),
                    &mut session,
                );
                if rc == 0 {
                    break;
                }
                if codec == AVC {
                    return Err(invalid(&format!("Аппаратный кодировщик недоступен · {rc}")));
                }
            }
            let mut enc = Self {
                session: Owned(session),
                force: truth(kVTEncodeFrameOptionKey_ForceKeyFrame),
                output,
                hardware: false,
                width: w,
                height: h,
                fps,
            };
            check(
                VTSessionSetProperty(session, kVTCompressionPropertyKey_RealTime, kCFBooleanTrue),
                "Режим реального времени",
            )?;
            check(
                VTSessionSetProperty(
                    session,
                    kVTCompressionPropertyKey_AllowFrameReordering,
                    kCFBooleanFalse,
                ),
                "Порядок кадров",
            )?;
            let _ = VTSessionSetProperty(
                session,
                kVTCompressionPropertyKey_ProfileLevel,
                if enc.output.hevc {
                    kVTProfileLevel_HEVC_Main_AutoLevel
                } else {
                    kVTProfileLevel_H264_High_AutoLevel
                },
            );
            integer(
                session,
                kVTCompressionPropertyKey_ExpectedFrameRate,
                fps as i32,
            );
            integer(
                session,
                kVTCompressionPropertyKey_MaxKeyFrameInterval,
                (fps * 3) as i32,
            );
            check(
                integer(session, kVTCompressionPropertyKey_AverageBitRate, bps),
                "Битрейт",
            )?;
            check(
                VTCompressionSessionPrepareToEncodeFrames(session),
                "Запуск кодировщика",
            )?;
            enc.hardware = is_hw(
                session,
                kVTCompressionPropertyKey_UsingHardwareAcceleratedVideoEncoder,
            );
            enc.output.stats.refresh.store(true, Release);
            Ok(enc)
        }
    }
    /// # Safety
    /// The caller must pass a live CVPixelBuffer owned through this call.
    pub unsafe fn encode(&self, pb: Ptr) -> io::Result<()> {
        if pb.is_null()
            || CVPixelBufferGetWidth(pb) != self.width as usize
            || CVPixelBufferGetHeight(pb) != self.height as usize
        {
            return Err(invalid("Размер кадра изменился"));
        }
        let props = if self.output.stats.refresh.swap(false, AcqRel) {
            self.force.0
        } else {
            null()
        };
        let now = crate::now_us();
        check(
            VTCompressionSessionEncodeFrame(
                self.session.0,
                pb,
                time(now as i64, 1_000_000),
                time(1, self.fps as i32),
                props,
                now as Ptr,
                null(),
            ),
            "Кодирование",
        )
    }
    pub fn complete(&self) {
        unsafe {
            VTCompressionSessionCompleteFrames(self.session.0, NONE);
        }
    }
    pub fn codec(&self) -> &'static str {
        if self.output.hevc {
            "HEVC"
        } else {
            "H.264"
        }
    }
}
impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe {
            self.complete();
            VTCompressionSessionInvalidate(self.session.0)
        }
    }
}

/// A retained AVSampleBufferVideoRenderer, handed to one decode thread.
/// Only thread-safe sample-buffer queue operations access the renderer.
pub struct Renderer(Owned);
unsafe impl Send for Renderer {}
unsafe impl Sync for Renderer {}
impl Renderer {
    /// # Safety
    /// The object must be the sampleBufferRenderer of an AVSampleBufferDisplayLayer.
    pub unsafe fn new(renderer: &O) -> Self {
        Self(Owned(CFRetain((renderer as *const O).cast_mut().cast())))
    }
    unsafe fn present(&self, image: Ptr) -> bool {
        let mut fmt = Owned(null());
        let mut video = Owned(null());
        if CMVideoFormatDescriptionCreateForImageBuffer(null(), image, &mut fmt.0) != 0 {
            return false;
        }
        let timing = Timing {
            duration: NONE,
            pts: CMClockGetTime(CMClockGetHostTimeClock()),
            dts: NONE,
        };
        if CMSampleBufferCreateReadyWithImageBuffer(null(), image, fmt.0, &timing, &mut video.0)
            != 0
        {
            return false;
        }
        let a = attachments(video.0);
        if !a.is_null() {
            CFDictionarySetValue(a, kCMSampleAttachmentKey_DisplayImmediately, kCFBooleanTrue)
        }
        let sink = self.0 .0.cast::<O>();
        let fault: bool = msg_send![sink, requiresFlushToResumeDecoding];
        let status: isize = msg_send![sink, status];
        if fault || status == 2 {
            let _: () = msg_send![sink, flush];
        }
        let sample = video.0.cast::<objc2_core_media::CMSampleBuffer>();
        let _: () = msg_send![sink,enqueueSampleBuffer:sample];
        true
    }
}
/// A read-only reference to a completed VideoToolbox decode. The pool cannot
/// recycle this image while the consumer owns the Core Foundation reference.
#[cfg(feature = "orca")]
pub struct DecodedImage(Owned);
#[cfg(feature = "orca")]
unsafe impl Send for DecodedImage {}
#[cfg(feature = "orca")]
impl DecodedImage {
    pub fn buffer(&self) -> Ptr {
        self.0 .0
    }
    pub fn size(&self) -> (u32, u32) {
        unsafe {
            (
                CVPixelBufferGetWidth(self.buffer()) as u32,
                CVPixelBufferGetHeight(self.buffer()) as u32,
            )
        }
    }
}

#[derive(Default)]
pub struct Display {
    pub frames: AtomicU64,
    pub failed: AtomicU64,
    pub elapsed: AtomicU64,
    pub size: AtomicU64,
    pub hardware: AtomicBool,
    pub renderer: Option<Renderer>,
    #[cfg(feature = "orca")]
    pub sink: Option<Arc<dyn Fn(DecodedImage) + Send + Sync>>,
}
unsafe extern "C" fn decoded(
    ctx: Ptr,
    sent: Ptr,
    rc: i32,
    _: u32,
    image: Ptr,
    _pts: CMTime,
    _dur: CMTime,
) {
    let state = &*ctx.cast::<Display>();
    if rc != 0 || image.is_null() {
        state.failed.fetch_add(1, Relaxed);
        return;
    }
    #[cfg(feature = "orca")]
    if let Some(sink) = &state.sink {
        sink(DecodedImage(Owned(CFRetain(image))));
    }
    if let Some(renderer) = state.renderer.as_ref() {
        if !objc2::rc::autoreleasepool(|_| renderer.present(image)) {
            state.failed.fetch_add(1, Relaxed);
            return;
        }
    }
    state.size.store(
        (CVPixelBufferGetWidth(image) as u64) << 32 | CVPixelBufferGetHeight(image) as u64,
        Relaxed,
    );
    state
        .elapsed
        .fetch_add(crate::now_us().saturating_sub(sent as u64), Relaxed);
    state.frames.fetch_add(1, Release);
}
struct DecoderSession {
    v: Owned,
    fmt: Owned,
}
impl Drop for DecoderSession {
    fn drop(&mut self) {
        unsafe {
            VTDecompressionSessionWaitForAsynchronousFrames(self.v.0);
            VTDecompressionSessionInvalidate(self.v.0)
        }
    }
}
pub struct Decoder {
    session: Option<DecoderSession>,
    params: Vec<u8>,
    pub display: Arc<Display>,
}
impl Decoder {
    pub fn new(display: Arc<Display>) -> Self {
        Self {
            session: None,
            params: vec![],
            display,
        }
    }
    pub fn push(&mut self, data: &[u8], key: bool) -> io::Result<()> {
        let (header, bytes) = split_frame(data, key)?;
        if key && (self.session.is_none() || header != self.params) {
            self.configure(header)?;
        }
        let s = self
            .session
            .as_ref()
            .ok_or_else(|| invalid("Ожидание опорного кадра"))?;
        unsafe {
            let mut b = Owned(null());
            let mut sample = Owned(null());
            let n = bytes.len();
            check(
                CMBlockBufferCreateWithMemoryBlock(
                    null(),
                    null(),
                    n,
                    null(),
                    null(),
                    0,
                    n,
                    0,
                    &mut b.0,
                ),
                "Видеобуфер",
            )?;
            check(
                CMBlockBufferReplaceDataBytes(bytes.as_ptr().cast_mut().cast(), b.0, 0, n),
                "Данные видео",
            )?;
            let timing = Timing {
                duration: NONE,
                pts: CMClockGetTime(CMClockGetHostTimeClock()),
                dts: NONE,
            };
            check(
                CMSampleBufferCreateReady(
                    null(),
                    b.0,
                    s.fmt.0,
                    1,
                    1,
                    &timing,
                    1,
                    &n,
                    &mut sample.0,
                ),
                "Видеокадр",
            )?;
            if !key {
                let a = attachments(sample.0);
                if !a.is_null() {
                    CFDictionarySetValue(a, kCMSampleAttachmentKey_NotSync, kCFBooleanTrue)
                }
            }
            let rc = VTDecompressionSessionDecodeFrame(
                s.v.0,
                sample.0,
                1,
                crate::now_us() as Ptr,
                null(),
            );
            if rc != 0 {
                self.session = None
            }
            check(rc, "Декодирование")
        }
    }
    fn configure(&mut self, header: &[u8]) -> io::Result<()> {
        unsafe {
            self.session = None;
            let n = header[0] as usize;
            let mut arrays = Vec::new();
            let mut lengths = Vec::new();
            let mut rest = &header[1..];
            for _ in 0..n {
                let size = u16::from_be_bytes([rest[0], rest[1]]) as usize;
                arrays.push(rest[2..].as_ptr());
                lengths.push(size);
                rest = &rest[2 + size..];
            }
            let mut f = Owned(null());
            let rc = if n == 3 {
                CMVideoFormatDescriptionCreateFromHEVCParameterSets(
                    null(),
                    n,
                    arrays.as_ptr(),
                    lengths.as_ptr(),
                    4,
                    null(),
                    &mut f.0,
                )
            } else {
                CMVideoFormatDescriptionCreateFromH264ParameterSets(
                    null(),
                    n,
                    arrays.as_ptr(),
                    lengths.as_ptr(),
                    4,
                    &mut f.0,
                )
            };
            check(rc, "Формат видео")?;
            let mut v = Owned(null());
            let cb = DecodeHandler {
                callback: decoded,
                ctx: Arc::as_ptr(&self.display).cast_mut().cast(),
            };
            let spec = truth(kVTVideoDecoderSpecification_RequireHardwareAcceleratedVideoDecoder);
            check(
                VTDecompressionSessionCreate(null(), f.0, spec.0, null(), &cb, &mut v.0),
                "Аппаратный декодер",
            )?;
            VTSessionSetProperty(v.0, kVTDecompressionPropertyKey_RealTime, kCFBooleanTrue);
            self.display.hardware.store(
                is_hw(
                    v.0,
                    kVTDecompressionPropertyKey_UsingHardwareAcceleratedVideoDecoder,
                ),
                Release,
            );
            self.params = header.to_vec();
            self.session = Some(DecoderSession { v, fmt: f });
            Ok(())
        }
    }
    pub fn drain(&mut self) {
        if let Some(s) = self.session.as_ref() {
            unsafe {
                VTDecompressionSessionWaitForAsynchronousFrames(s.v.0);
            }
        }
    }
}
fn split_frame(data: &[u8], key: bool) -> io::Result<(&[u8], &[u8])> {
    let mut start = 0;
    if key {
        let n = data.first().copied().unwrap_or_default();
        if !(2..=3).contains(&n) {
            return Err(invalid("Неверный кодек"));
        }
        start = 1;
        for _ in 0..n {
            if start + 2 > data.len() {
                return Err(invalid("Неполный заголовок"));
            }
            let len = u16::from_be_bytes([data[start], data[start + 1]]) as usize;
            if len == 0 || start + len + 2 > data.len() {
                return Err(invalid("Неверный заголовок"));
            }
            start += len + 2;
        }
    }
    let mut off = start;
    if data.len() < start + 5 {
        return Err(invalid("Нет видеоданных"));
    }
    while off < data.len() {
        if off + 4 > data.len() {
            return Err(invalid("Неполный кадр"));
        }
        let n = u32::from_be_bytes(data[off..off + 4].try_into().unwrap()) as usize;
        if n == 0 || off + n + 4 > data.len() {
            return Err(invalid("Неполные данные"));
        }
        off += n + 4;
    }
    Ok(data.split_at(start))
}
/// The panel and the full-screen presenter consume one Annex B access unit per
/// packet. Validate all lengths before replacing the size fields, in place.
#[cfg(feature = "orca")]
pub fn annex_b_avc(mut bytes: Vec<u8>, key: bool) -> io::Result<Vec<u8>> {
    let (header, _) = split_frame(&bytes, key)?;
    let mut at = header.len();
    const START: [u8; 4] = [0, 0, 0, 1];
    if key {
        if header[0] != 2 {
            return Err(invalid("Expected H.264 parameter sets"));
        }
        let sps_len = u16::from_be_bytes([header[1], header[2]]) as usize;
        // [count, len16, SPS, len16, PPS] => [start, SPS, start, PPS].
        bytes.splice(0..3, START);
        bytes.splice(4 + sps_len..6 + sps_len, START);
        at += 3;
    }
    while at < bytes.len() {
        let field = &mut bytes[at..at + 4];
        let n = u32::from_be_bytes(field.try_into().unwrap()) as usize;
        field.copy_from_slice(&START);
        at += n + 4;
    }
    Ok(bytes)
}

/// Convert the existing full-desktop feed from Annex B. Preserve the exact compressed picture.
pub fn annex(data: &[u8], avc: bool, key: bool) -> io::Result<Vec<u8>> {
    let mut sets = [&[][..]; 3];
    let mut payload = Vec::with_capacity(data.len() + 32);
    let mut i = 0;
    let find = |from: usize| {
        data[from..]
            .windows(3)
            .position(|w| w == [0, 0, 1])
            .map(|pos| pos + from)
            .unwrap_or(data.len())
    };
    i = find(i);
    while i + 4 < data.len() {
        let start = i + 3;
        i = find(start);
        let mut stop = i;
        while stop > start + 2 && data[stop - 1] == 0 {
            stop -= 1
        }
        if stop <= start + 1 {
            continue;
        }
        let unit = &data[start..stop];
        let kind = if avc {
            unit[0] & 31
        } else {
            (unit[0] >> 1) & 63
        };
        if avc && (7..=8).contains(&kind) {
            sets[(kind - 7) as usize] = unit;
        } else if !avc && (32..=34).contains(&kind) {
            sets[(kind - 32) as usize] = unit;
        } else if if avc {
            (1..=6).contains(&kind)
        } else {
            kind <= 31 || kind == 39 || kind == 40
        } {
            payload.extend_from_slice(&(unit.len() as u32).to_be_bytes());
            payload.extend_from_slice(unit);
        }
    }
    if key {
        let n = if avc { 2 } else { 3 };
        let mut ret = Vec::with_capacity(data.len() + 64);
        ret.push(n as u8);
        for set in &sets[..n] {
            if set.is_empty() || set.len() > 65535 {
                return Err(invalid("Нет параметров кодека"));
            }
            ret.extend_from_slice(&(set.len() as u16).to_be_bytes());
            ret.extend_from_slice(set);
        }
        ret.extend_from_slice(&payload);
        return Ok(ret);
    }
    Ok(payload)
}
#[cfg(test)]
mod tests {
    #[cfg(feature = "orca")]
    #[test]
    fn panel_annex_b() {
        for key in [true, false] {
            let mut input = Vec::new();
            if key {
                input.extend_from_slice(&[0, 0, 0, 1, 0x67, 100, 0, 42, 0, 0, 0, 1, 0x68, 42]);
            }
            input.extend_from_slice(&[0, 0, 0, 1, 0x06, 41, 0, 0, 0, 1, 0x65, 1, 2, 3, 4]);
            let compressed = annex(&input, true, key).unwrap();
            for n in 0..compressed.len() {
                if annex_b_avc(compressed[..n].to_vec(), key).is_ok() {
                    // A complete, shorter unit may still be a legal access unit.
                    assert_eq!(n + 9, compressed.len());
                }
            }
            assert_eq!(annex_b_avc(compressed, key).unwrap(), input);
        }
    }
    use super::*;
    #[test]
    fn rejects_truncated_frames() {
        for data in [
            &[][..],
            &[3],
            &[2, 0, 2, 3, 4],
            &[4, 14],
            &[2, 255, 255, 0, 0, 1],
        ] {
            assert!(split_frame(data, true).is_err());
        }
        assert!(split_frame(&[0, 0, 0, 5, 1, 2], false).is_err());
    }
    #[test]
    fn desktop() {
        let p = annex(
            &[0, 0, 0, 1, 7, 9, 0, 0, 1, 8, 7, 0, 0, 0, 1, 5, 9],
            true,
            true,
        )
        .unwrap();
        assert_eq!(
            split_frame(&p, true).unwrap(),
            (&[2, 0, 2, 7, 9, 0, 2, 8, 7][..], &[0, 0, 0, 2, 5, 9][..])
        );
    }
}
