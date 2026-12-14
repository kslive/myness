//! Single-window filter, native backing scale and process-scoped audio adapted
//! from OpenUU ScreenCaptureEngine/HostAudioStreamer. MIT © 2026 onekb.
use super::catalog;
use crate::{apple::*, audio, invalid, media::*, wire::Out, Reply, Window};
use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::{
    define_class, msg_send, rc::Retained, runtime::ProtocolObject, AnyThread, DefinedClass,
};
use objc2_core_media::CMSampleBuffer;
use objc2_foundation::{NSArray, NSError, NSObject, NSObjectProtocol, NSRect};
use objc2_screen_capture_kit::*;
use std::{
    io,
    sync::{
        atomic::{AtomicBool, Ordering::*},
        mpsc, Arc, Mutex,
    },
    time::Duration,
};
#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGMainDisplayID() -> u32;
    fn CGDisplayBounds(id: u32) -> NSRect;
}
pub fn screen_rect() -> NSRect {
    unsafe { CGDisplayBounds(CGMainDisplayID()) }
}
pub fn desktop() -> Window {
    let b = screen_rect();
    Window {
        id: 0,
        pid: 0,
        app: String::new(),
        title: "Экран".into(),
        w: b.size.width,
        h: b.size.height,
        visible: true,
    }
}
/// SCShareableContent is an immutable list retained across its completion queue.
struct Snapshot(Retained<SCShareableContent>);
unsafe impl Send for Snapshot {}
fn content(own: bool) -> io::Result<Retained<SCShareableContent>> {
    unsafe {
        let (tx, rx) = mpsc::sync_channel(1);
        let b = RcBlock::new(move |list: *mut SCShareableContent, _: *mut NSError| {
            let _ = tx.send(Retained::retain(list).map(Snapshot));
        });
        if own {
            SCShareableContent::getCurrentProcessShareableContentWithCompletionHandler(&b)
        } else {
            SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(true,false,&b)
        }
        rx.recv_timeout(Duration::from_secs(8))
            .ok()
            .flatten()
            .map(|x| x.0)
            .ok_or_else(|| {
                invalid("Не удалось получить окно. Проверь разрешение на запись экрана.")
            })
    }
}
struct Frames {
    enc: Encoder,
    last: Option<Pixel>,
    crop: Option<super::aperture::Transfer>,
    window: bool,
}
struct Pixel(Owned);
// CVPixelBuffers are IOSurfaces retained by a serial callback, read when requesting a key frame.
unsafe impl Send for Pixel {}
struct Ivars {
    frames: Mutex<Option<Frames>>,
    audio: Option<Out>,
    stats: Arc<Counters>,
    stopped: AtomicBool,
}
define_class!(
    #[unsafe(super=NSObject)]
    #[ivars=Ivars]
    struct Sink;
    unsafe impl NSObjectProtocol for Sink {}
    unsafe impl SCStreamDelegate for Sink {
        #[unsafe(method(stream:didStopWithError:))]
        unsafe fn stopped(&self, _: &SCStream, _: &NSError) {
            self.ivars().stopped.store(true, Release)
        }
    }
    unsafe impl SCStreamOutput for Sink {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        unsafe fn output(&self, _: &SCStream, sample: &CMSampleBuffer, ty: SCStreamOutputType) {
            let ctx = self.ivars();
            let raw = (sample as *const CMSampleBuffer).cast_mut().cast();
            if ty == SCStreamOutputType::Audio {
                if let Some(tx) = &ctx.audio {
                    audio::send(raw, tx)
                }
                return;
            }
            if ty != SCStreamOutputType::Screen {
                return;
            }
            let pb = CMSampleBufferGetImageBuffer(raw);
            if pb.is_null() {
                return;
            }
            let a = CMSampleBufferGetSampleAttachmentsArray(raw, 0);
            if !a.is_null() && CFArrayGetCount(a) > 0 {
                let d = CFArrayGetValueAtIndex(a, 0);
                let status =
                    CFDictionaryGetValue(d, SCStreamFrameInfoStatus as *const _ as Ptr).cast::<O>();
                if !status.is_null() {
                    let code: isize = msg_send![status, integerValue];
                    if code != 0 {
                        return;
                    }
                }
            }
            let Ok(mut guard) = ctx.frames.try_lock() else {
                return;
            };
            let Some(frame) = guard.as_mut() else { return };
            if CVPixelBufferGetWidth(pb) != frame.enc.width as usize
                || CVPixelBufferGetHeight(pb) != frame.enc.height as usize
            {
                return;
            }
            let info = if frame.window && !a.is_null() && CFArrayGetCount(a) > 0 {
                CFArrayGetValueAtIndex(a, 0)
            } else {
                std::ptr::null_mut()
            };
            let Some(pixel) =
                super::aperture::normalize(&mut frame.crop, pb, info, frame.last.is_some())
            else {
                return;
            };
            let pb = pixel.0;
            frame.last = Some(Pixel(pixel));
            if frame.enc.encode(pb).is_err() {
                ctx.stats.bad.store(true, Release);
            }
        }
    }
);
struct Stream {
    stream: Retained<SCStream>,
    sink: Retained<Sink>,
}
impl Stream {
    fn start(
        filter: &SCContentFilter,
        cfg: &SCStreamConfiguration,
        frames: Option<Frames>,
        audio: Option<Out>,
        stats: Arc<Counters>,
    ) -> io::Result<Self> {
        unsafe {
            let is_audio = audio.is_some();
            let alloc = Sink::alloc().set_ivars(Ivars {
                frames: Mutex::new(frames),
                audio,
                stats,
                stopped: AtomicBool::new(false),
            });
            let sink: Retained<Sink> = msg_send![super(alloc), init];
            let stream = SCStream::initWithFilter_configuration_delegate(
                SCStream::alloc(),
                filter,
                cfg,
                Some(ProtocolObject::from_ref(&*sink)),
            );
            let queue = DispatchQueue::new(
                if is_audio {
                    "org.myness.window.audio"
                } else {
                    "org.myness.window.frames"
                },
                None,
            );
            stream
                .addStreamOutput_type_sampleHandlerQueue_error(
                    ProtocolObject::from_ref(&*sink),
                    if is_audio {
                        SCStreamOutputType::Audio
                    } else {
                        SCStreamOutputType::Screen
                    },
                    Some(&queue),
                )
                .map_err(|e| invalid(&format!("Не удалось создать поток · {}", e.code())))?;
            let (tx, rx) = mpsc::sync_channel(1);
            let cb = RcBlock::new(move |err: *mut NSError| {
                let _ = tx.send(err.as_ref().map(|e| e.code()).unwrap_or_default());
            });
            stream.startCaptureWithCompletionHandler(Some(&cb));
            let result = Self { stream, sink };
            let rc = rx
                .recv_timeout(Duration::from_secs(7))
                .map_err(|_| invalid("Нет ответа от захвата экрана"))?;
            if rc != 0 {
                return Err(invalid(&format!("macOS не разрешила захват · {rc}")));
            }
            Ok(result)
        }
    }
}
impl Drop for Stream {
    fn drop(&mut self) {
        unsafe {
            self.stream.stopCaptureWithCompletionHandler(None);
            if let Ok(mut g) = self.sink.ivars().frames.lock() {
                *g = None;
            }
        }
    }
}
fn settings(w: f64, h: f64, scale: f64, q: u8) -> (u32, u32, u32, i32) {
    let (cap, fps, bpp) = match q {
        1 => (1440., 45, 2.4),
        2 => (2048., 60, 3.8),
        3 => (3840., 60, 5.1),
        4 => (1160., 24, 2.6),
        _ => (2880., 60, 4.0),
    };
    let ratio = scale.clamp(1., 2.).min(cap / w.max(h));
    let px = |n: f64| (((n * ratio).round().clamp(64., 3840.) as u32) + 1) & !1;
    let (width, height) = (px(w), px(h));
    let rate = ((width * height) as f64 * bpp).clamp(1_500_000., 44_000_000.) as i32;
    (width, height, fps, rate)
}
fn config(
    w: u32,
    h: u32,
    fps: u32,
    window: &Window,
    cursor: bool,
) -> Retained<SCStreamConfiguration> {
    let desktop = window.id == 0;
    unsafe {
        let cfg = SCStreamConfiguration::new();
        cfg.setWidth(w as _);
        cfg.setHeight(h as _);
        cfg.setMinimumFrameInterval(time(1, fps as i32));
        cfg.setPixelFormat(NV12);
        // During live resizing the source is normalized onto the existing encoder
        // surface. The client already knows the new shape. Letterboxing it a second
        // time produces black strips that outlive the drag by a few frames.
        cfg.setScalesToFit(true);
        cfg.setPreservesAspectRatio(desktop);
        cfg.setQueueDepth(3);
        cfg.setShowsCursor(cursor);
        cfg.setCaptureResolution(SCCaptureResolutionType::Best);
        cfg.setCapturesAudio(false);
        if !desktop {
            cfg.setDestinationRect(r(0., 0., w as f64, h as f64));
            cfg.setIgnoreShadowsSingleWindow(true);
            cfg.setIgnoreGlobalClipSingleWindow(true);
            cfg.setShouldBeOpaque(true);
            // Android Emulator attaches its tool strip as a second Qt window.
            // Compositing it would squeeze the device into a fraction of the
            // video while pointer coordinates still cover the device alone.
            cfg.setIncludeChildWindows(window.app != crate::live::ANDROID);
        }
        cfg
    }
}
pub struct Capture {
    video: Stream,
    sound: Option<Stream>,
    pub window: Window,
    pub stats: Arc<Counters>,
    quality: u8,
    scale: f64,
    tx: Out,
    cursor: bool,
}
// The Android SDK is an unbundled Qt process. The library's Android id
// is synthetic and can never be compared to a macOS bundle identifier.
// Check the selected CGWindowID, a fresh WindowServer PID and the SDK
// executable. If ScreenCaptureKit supplies a PID it must agree as well.
fn android_target(
    window: &Window,
    sc_id: u32,
    sc_pid: Option<i32>,
    verified: impl FnOnce() -> bool,
) -> bool {
    window.id != 0
        && window.id == sc_id
        && window.pid > 0
        && window.app == crate::live::ANDROID
        && crate::live::android_device(&window.title)
        && sc_pid.is_none_or(|pid| pid == window.pid)
        && verified()
}
impl Capture {
    pub fn new(window: Window, quality: u8, tx: Out, own: bool, cursor: bool) -> io::Result<Self> {
        unsafe {
            let screen = window.id == 0;
            if own && (screen || window.pid as u32 != std::process::id()) {
                return Err(invalid("Тест доступен только для своего окна"));
            }
            if !own && !access().capture {
                return Err(invalid("На Маке не разрешена запись экрана"));
            }
            let targets = content(own)?;
            let filter = if screen {
                let display = targets
                    .displays()
                    .iter()
                    .find(|d| d.displayID() == CGMainDisplayID())
                    .ok_or_else(|| invalid("Дисплей недоступен"))?;
                SCContentFilter::initWithDisplay_excludingWindows(
                    SCContentFilter::alloc(),
                    &display,
                    &NSArray::new(),
                )
            } else {
                let target = targets
                    .windows()
                    .iter()
                    .find(|w| {
                        if w.windowID() != window.id {
                            return false;
                        }
                        let owner = w.owningApplication();
                        if !own && window.app == crate::live::ANDROID {
                            return android_target(
                                &window,
                                w.windowID(),
                                owner.map(|a| a.processID()),
                                || {
                                    catalog::android_owner(window.pid)
                                        && catalog::bounds(window.id, window.pid).is_some()
                                },
                            );
                        }
                        owner.is_some_and(|app| {
                            app.processID() == window.pid
                                && (own || app.bundleIdentifier().to_string() == window.app)
                        })
                    })
                    .ok_or_else(|| invalid("Окно уже закрыто или скрыто"))?;
                SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &target)
            };
            let scale = filter.pointPixelScale() as f64;
            let stats = Arc::new(Counters::default());
            let (w, h, fps, bps) = settings(window.w, window.h, scale, quality);
            let enc = Encoder::new(w, h, fps, bps, tx.clone(), stats.clone())?;
            tx.send(&Reply::Format {
                window: window.clone(),
                w,
                h,
                fps,
                hardware: enc.hardware,
                codec: enc.codec().into(),
            })?;
            let cfg = config(w, h, fps, &window, cursor);
            let video = Stream::start(
                &filter,
                &cfg,
                Some(Frames {
                    enc,
                    last: None,
                    crop: None,
                    window: !screen,
                }),
                None,
                stats.clone(),
            )?;
            Ok(Self {
                video,
                sound: None,
                window,
                quality,
                stats,
                scale,
                tx,
                cursor,
            })
        }
    }
    // Only the synthetic self-check calls this helper. It samples aggregate
    // luma at four edges and never retains or exports a screen image.
    pub(super) fn probe_edges(&self) -> Option<[u8; 4]> {
        if self.window.pid as u32 != std::process::id()
            || self.window.app != crate::live::ANDROID
            || self.window.title != "Synthetic QA"
        {
            return None;
        }
        let guard = self.video.sink.ivars().frames.lock().ok()?;
        let buffer = guard.as_ref()?.last.as_ref()?.0 .0;
        unsafe { super::probe::edges(buffer) }
    }
    pub fn refresh(&self) {
        self.stats.refresh.store(true, Release);
        if let Ok(g) = self.video.sink.ivars().frames.lock() {
            if let Some(frame) = g.as_ref() {
                if let Some(pb) = &frame.last {
                    unsafe {
                        let _ = frame.enc.encode(pb.0 .0);
                    }
                }
            }
        }
    }
    pub fn geometry(&self) -> Option<NSRect> {
        if self.window.id == 0 {
            Some(screen_rect())
        } else {
            catalog::bounds(self.window.id, self.window.pid)
        }
    }
    pub fn set_quality(&mut self, q: u8) -> io::Result<()> {
        self.quality = q;
        self.resize(true)
    }
    pub fn resize(&mut self, force: bool) -> io::Result<()> {
        if self.video.sink.ivars().stopped.load(Acquire) || self.stats.bad.load(Acquire) {
            return Err(invalid("Захват остановлен"));
        }
        let b = self.geometry().ok_or_else(|| invalid("Окно закрыто"))?.size;
        if b.width < 32. || b.height < 32. {
            return Ok(());
        }
        if !force && (b.width - self.window.w).abs() < 2. && (b.height - self.window.h).abs() < 2. {
            return Ok(());
        }
        let (w, h, fps, bps) = settings(b.width, b.height, self.scale, self.quality);
        let cfg = config(w, h, fps, &self.window, self.cursor);
        let frames = self.video.sink.ivars().frames.lock().unwrap();
        if !force
            && frames
                .as_ref()
                .is_some_and(|f| f.enc.width == w && f.enc.height == h && f.enc.fps == fps)
        {
            self.window.w = b.width;
            self.window.h = b.height;
            let enc = &frames.as_ref().unwrap().enc;
            return self.tx.send(&Reply::Format {
                window: self.window.clone(),
                w,
                h,
                fps,
                hardware: enc.hardware,
                codec: enc.codec().into(),
            });
        }
        drop(frames);
        let enc = Encoder::new(w, h, fps, bps, self.tx.clone(), self.stats.clone())?;
        let mut frames = self.video.sink.ivars().frames.lock().unwrap();
        *frames = None;
        self.window.w = b.width;
        self.window.h = b.height;
        self.tx.send(&Reply::Format {
            window: self.window.clone(),
            w,
            h,
            fps,
            hardware: enc.hardware,
            codec: enc.codec().into(),
        })?;
        *frames = Some(Frames {
            enc,
            last: None,
            crop: None,
            window: self.window.id != 0,
        });
        drop(frames);
        let stats = self.stats.clone();
        let cb = RcBlock::new(move |err: *mut NSError| {
            if !err.is_null() {
                stats.bad.store(true, Release)
            }
        });
        unsafe {
            self.video
                .stream
                .updateConfiguration_completionHandler(&cfg, Some(&cb))
        }
        Ok(())
    }
    pub fn audio(&mut self, on: bool) -> io::Result<()> {
        unsafe {
            self.sound = None;
            if !on {
                return Ok(());
            }
            let targets = content(false)?;
            let display = targets
                .displays()
                .iter()
                .find(|d| d.displayID() == CGMainDisplayID())
                .ok_or_else(|| invalid("Нет дисплея"))?;
            let filter = if self.window.id == 0 {
                SCContentFilter::initWithDisplay_excludingWindows(
                    SCContentFilter::alloc(),
                    &display,
                    &NSArray::new(),
                )
            } else {
                let app = targets
                    .applications()
                    .iter()
                    .find(|a| {
                        a.processID() == self.window.pid
                            && if self.window.app == crate::live::ANDROID {
                                android_target(
                                    &self.window,
                                    self.window.id,
                                    Some(a.processID()),
                                    || {
                                        catalog::android_owner(self.window.pid)
                                            && catalog::bounds(self.window.id, self.window.pid)
                                                .is_some()
                                    },
                                )
                            } else {
                                a.bundleIdentifier().to_string() == self.window.app
                            }
                    })
                    .ok_or_else(|| invalid("Приложение недоступно для аудио"))?;
                SCContentFilter::initWithDisplay_includingApplications_exceptingWindows(
                    SCContentFilter::alloc(),
                    &display,
                    &NSArray::from_slice(&[&*app]),
                    &NSArray::new(),
                )
            };
            let cfg = SCStreamConfiguration::new();
            cfg.setWidth(2);
            cfg.setHeight(2);
            cfg.setMinimumFrameInterval(time(1, 1));
            cfg.setCapturesAudio(true);
            cfg.setSampleRate(48000);
            cfg.setChannelCount(2);
            cfg.setExcludesCurrentProcessAudio(true);
            self.sound = Some(Stream::start(
                &filter,
                &cfg,
                None,
                Some(self.tx.clone()),
                Arc::new(Counters::default()),
            )?);
            Ok(())
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_emulator_excludes_attached_windows() {
        let mut w = Window {
            id: 21,
            pid: 32,
            app: crate::live::ANDROID.into(),
            title: "Android Emulator - Demo:5554".into(),
            w: 400.,
            h: 800.,
            visible: true,
        };
        for (width, height) in [(400, 800), (1440, 720)] {
            w.app = crate::live::ANDROID.into();
            let device = config(width, height, 60, &w, false);
            w.app = "org.example.App".into();
            let document = config(width, height, 30, &w, true);
            unsafe {
                assert!(!device.includeChildWindows());
                assert!(document.includeChildWindows());
                assert!(!device.preservesAspectRatio());
            }
        }
        w.id = 0;
        assert!(unsafe { config(1920, 1080, 30, &w, true).preservesAspectRatio() });
    }

    #[test]
    fn unbundled_device_needs_the_exact_verified_window() {
        let mut w = Window {
            id: 21,
            pid: 32,
            app: crate::live::ANDROID.into(),
            title: "Android Emulator - Demo:5554".into(),
            w: 400.,
            h: 800.,
            visible: true,
        };
        assert!(android_target(&w, 21, Some(32), || true));
        assert!(android_target(&w, 21, None, || true));
        assert!(!android_target(&w, 21, Some(33), || true));
        assert!(!android_target(&w, 22, Some(32), || true));
        assert!(!android_target(&w, 21, None, || false));
        w.title = "Extended controls".into();
        assert!(!android_target(&w, 21, Some(32), || true));
        w.title = "Android Emulator - Demo".into();
        w.app = "org.example.editor".into();
        assert!(!android_target(&w, 21, Some(32), || true));
    }
    #[test]
    fn size() {
        assert_eq!(settings(900., 620., 2., 2).0, 1800);
        for size in [(341., 904.), (3320., 1024.), (1790., 1730.)] {
            for q in 0..5 {
                let (w, h, fps, _) = settings(size.0, size.1, 2., q);
                assert!(w % 2 == 0 && h % 2 == 0 && w <= 3840 && h <= 3840 && fps <= 60);
                assert!((w as f64 / h as f64 - size.0 / size.1).abs() < 0.03);
            }
        }
    }
}
