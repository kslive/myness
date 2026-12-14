//! Independent windows may have a smaller content rectangle than the
//! IOSurface during live resize. Use the system-reported rect, never infer
//! padding from black pixels (dark applications can legitimately be black).
use crate::{
    apple::*,
    media::{CVPixelBufferGetHeight, CVPixelBufferGetWidth, NV12},
};
use objc2::{class, msg_send};
use objc2_foundation::NSRect;
use objc2_screen_capture_kit::{SCStreamFrameInfoContentRect, SCStreamFrameInfoScaleFactor};
use std::ptr::null_mut as null;
#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGRectMakeWithDictionaryRepresentation(dict: Ptr, rect: *mut NSRect) -> bool;
}
#[link(name = "CoreVideo", kind = "framework")]
extern "C" {
    fn CVBufferCopyAttachment(b: Ptr, k: Ptr, mode: *mut u32) -> Ptr;
    fn CVBufferSetAttachment(b: Ptr, k: Ptr, v: Ptr, mode: u32);
    fn CVBufferRemoveAttachment(b: Ptr, k: Ptr);
    fn CVPixelBufferPoolCreate(a: Ptr, attrs: Ptr, buffers: Ptr, pool: *mut Ptr) -> i32;
    fn CVPixelBufferPoolCreatePixelBuffer(a: Ptr, pool: Ptr, image: *mut Ptr) -> i32;
    static kCVPixelBufferPixelFormatTypeKey: Ptr;
    static kCVPixelBufferIOSurfacePropertiesKey: Ptr;
    static kCVPixelBufferWidthKey: Ptr;
    static kCVPixelBufferHeightKey: Ptr;
    static kCVImageBufferCleanApertureKey: Ptr;
    static kCVImageBufferCleanApertureWidthKey: Ptr;
    static kCVImageBufferCleanApertureHeightKey: Ptr;
    static kCVImageBufferCleanApertureHorizontalOffsetKey: Ptr;
    static kCVImageBufferCleanApertureVerticalOffsetKey: Ptr;
    static kCVImageBufferPixelAspectRatioKey: Ptr;
}
#[link(name = "VideoToolbox", kind = "framework")]
extern "C" {
    fn VTPixelTransferSessionCreate(a: Ptr, session: *mut Ptr) -> i32;
    fn VTPixelTransferSessionTransferImage(session: Ptr, from: Ptr, to: Ptr) -> i32;
    fn VTPixelTransferSessionInvalidate(s: Ptr);
    fn VTSessionSetProperty(session: Ptr, name: Ptr, key: Ptr) -> i32;
    static kVTPixelTransferPropertyKey_ScalingMode: Ptr;
    static kVTScalingMode_CropSourceToCleanAperture: Ptr;
}
fn aperture(rect: NSRect, scale: f64, w: f64, h: f64) -> Option<[f64; 4]> {
    let [x, y, a, b] = [
        rect.origin.x,
        rect.origin.y,
        rect.size.width,
        rect.size.height,
    ]
    .map(|v| v * scale);
    if ![x, y, a, b].iter().all(|v| v.is_finite())
        || a < 20.
        || b < 20.
        || x < -1.
        || y < -1.
        || x + a > w + 2.
        || y + b > h + 2.
    {
        return None;
    }
    if w - a < 2.1 && h - b < 2.1 {
        return None;
    }
    let even = |v: f64| (v.floor() as usize & !1) as f64;
    let (a, b) = (even(a), even(b));
    Some([a, b, even(x) + (a - w) / 2., even(y) + (b - h) / 2.])
}
unsafe fn numbers(dict: &O, keys: [Ptr; 4], values: [f64; 4]) {
    for (name, value) in keys.into_iter().zip(values) {
        let number: R = msg_send![class!(NSNumber),numberWithDouble:value];
        let _: () = msg_send![dict,setObject:&*number,forKey:name.cast::<O>()];
    }
}
#[link(name = "CoreVideo", kind = "framework")]
extern "C" {
    fn CVPixelBufferLockBaseAddress(b: Ptr, flags: usize) -> i32;
    fn CVPixelBufferUnlockBaseAddress(b: Ptr, flags: usize) -> i32;
    fn CVPixelBufferGetBytesPerRowOfPlane(b: Ptr, plane: usize) -> usize;
    fn CVPixelBufferGetBaseAddressOfPlane(b: Ptr, plane: usize) -> *const u8;
    fn CVPixelBufferGetPixelFormatType(b: Ptr) -> u32;
}
// Synthetic probes found that, while the surface is changing size, Window
// Server can label a frame complete before the new top strip has been painted.
// A sudden *thin* zero strip across a bright edge may hold the previous frame
// once. Never infer crop geometry from pixel values, skip two frames in a row,
// or map the surface for the normal, unpadded path.
pub unsafe fn with_luma<T>(
    buffer: Ptr,
    f: impl FnOnce(usize, usize, &dyn Fn(usize, usize) -> u8) -> T,
) -> Option<T> {
    if CVPixelBufferGetPixelFormatType(buffer) != NV12
        || CVPixelBufferLockBaseAddress(buffer, 1) != 0
    {
        return None;
    }
    let base = CVPixelBufferGetBaseAddressOfPlane(buffer, 0);
    let stride = CVPixelBufferGetBytesPerRowOfPlane(buffer, 0);
    let w = CVPixelBufferGetWidth(buffer);
    let h = CVPixelBufferGetHeight(buffer);
    let values = if !base.is_null() && w > 48 && h > 48 && stride >= w {
        let data = std::slice::from_raw_parts(base, stride * h);
        Some(f(w, h, &|x, y| data[stride * y + x]))
    } else {
        None
    };
    CVPixelBufferUnlockBaseAddress(buffer, 1);
    values
}
fn blank_strip(w: usize, _h: usize, y: &dyn Fn(usize, usize) -> u8) -> bool {
    let xs = [1, 2, 3, 4, 5].map(|x| x * w / 6);
    xs.iter().all(|&x| y(x, 7) <= 24) && xs.iter().all(|&x| y(x, 24) > 30)
}
#[derive(Default)]
struct Guard {
    was_blank: bool,
    settling: u8,
    previous: Option<[f64; 4]>,
}
impl Guard {
    fn hold(&mut self, geometry: [f64; 4], blank: impl FnOnce() -> bool) -> bool {
        // The compositor can publish the unfinished strip on the second
        // sample after a geometry change. Check the first three only.
        if self.previous.replace(geometry) != Some(geometry) {
            self.settling = 3;
        }
        if self.settling == 0 {
            return false;
        }
        self.settling -= 1;
        let current = blank();
        let hold = current && !self.was_blank;
        self.was_blank = current;
        hold
    }
}
pub struct Transfer {
    session: Owned,
    pool: Owned,
    guard: Guard,
}
// Both handles belong to a single Frames instance, accessed under its mutex.
unsafe impl Send for Transfer {}
impl Drop for Transfer {
    fn drop(&mut self) {
        unsafe { VTPixelTransferSessionInvalidate(self.session.0) }
    }
}
impl Transfer {
    unsafe fn create(w: f64, h: f64) -> Option<Self> {
        let mut session = Owned(null());
        let mut pool = Owned(null());
        let d: R = msg_send![class!(NSMutableDictionary), dictionary];
        for (k, v) in [
            (kCVPixelBufferWidthKey, w as u32),
            (kCVPixelBufferHeightKey, h as u32),
            (kCVPixelBufferPixelFormatTypeKey, NV12),
        ] {
            let n: R = msg_send![class!(NSNumber),numberWithUnsignedInt:v];
            let _: () = msg_send![&*d,setObject:&*n,forKey:k.cast::<O>()];
        }
        let props: R = msg_send![class!(NSDictionary), dictionary];
        let _: () = msg_send![&*d,setObject:&*props,forKey:kCVPixelBufferIOSurfacePropertiesKey.cast::<O>()];
        if CVPixelBufferPoolCreate(
            null(),
            null(),
            (&*d as *const O).cast_mut().cast(),
            &mut pool.0,
        ) != 0
            || VTPixelTransferSessionCreate(null(), &mut session.0) != 0
        {
            return None;
        }
        let this = Self {
            session,
            pool,
            guard: Guard::default(),
        };
        (VTSessionSetProperty(
            this.session.0,
            kVTPixelTransferPropertyKey_ScalingMode,
            kVTScalingMode_CropSourceToCleanAperture,
        ) == 0)
            .then_some(this)
    }
    unsafe fn crop(&self, source: Ptr, values: [f64; 4]) -> Option<Owned> {
        let mut dest = Owned(null());
        if CVPixelBufferPoolCreatePixelBuffer(null(), self.pool.0, &mut dest.0) != 0 {
            return None;
        }
        let d: R = msg_send![class!(NSMutableDictionary), dictionary];
        numbers(
            &d,
            [
                kCVImageBufferCleanApertureWidthKey,
                kCVImageBufferCleanApertureHeightKey,
                kCVImageBufferCleanApertureHorizontalOffsetKey,
                kCVImageBufferCleanApertureVerticalOffsetKey,
            ],
            values,
        );
        let mut mode = 0;
        let old = Owned(CVBufferCopyAttachment(
            source,
            kCVImageBufferCleanApertureKey,
            &mut mode,
        ));
        CVBufferSetAttachment(
            source,
            kCVImageBufferCleanApertureKey,
            (&*d as *const O).cast_mut().cast(),
            1,
        );
        let rc = VTPixelTransferSessionTransferImage(self.session.0, source, dest.0);
        if old.0.is_null() {
            CVBufferRemoveAttachment(source, kCVImageBufferCleanApertureKey)
        } else {
            CVBufferSetAttachment(source, kCVImageBufferCleanApertureKey, old.0, mode)
        }
        if rc != 0 {
            return None;
        }
        CVBufferRemoveAttachment(dest.0, kCVImageBufferPixelAspectRatioKey);
        CVBufferRemoveAttachment(dest.0, kCVImageBufferCleanApertureKey);
        Some(dest)
    }
}
/// Fast path retains the original IOSurface. A temporary pool exists only
/// during an actual change in aspect ratio, until the encoder settles.
pub unsafe fn normalize(
    slot: &mut Option<Transfer>,
    source: Ptr,
    info: Ptr,
    has_previous: bool,
) -> Option<Owned> {
    if info.is_null() {
        return Some(Owned(CFRetain(source)));
    }
    let data = CFDictionaryGetValue(info, SCStreamFrameInfoContentRect as *const _ as Ptr);
    let factor = CFDictionaryGetValue(info, SCStreamFrameInfoScaleFactor as *const _ as Ptr);
    let mut rect = NSRect::default();
    if data.is_null()
        || factor.is_null()
        || !CGRectMakeWithDictionaryRepresentation(data, &mut rect)
    {
        return Some(Owned(CFRetain(source)));
    }
    let scale: f64 = msg_send![factor.cast::<O>(), doubleValue];
    let (w, h) = (
        CVPixelBufferGetWidth(source) as f64,
        CVPixelBufferGetHeight(source) as f64,
    );
    let Some(crop) = aperture(rect, scale, w, h) else {
        if let Some(t) = slot.as_mut() {
            t.guard = Guard::default()
        }
        return Some(Owned(CFRetain(source)));
    };
    objc2::rc::autoreleasepool(|_| {
        if slot.is_none() {
            *slot = Transfer::create(w, h)
        }
        let Some(result) = slot.as_ref().and_then(|t| t.crop(source, crop)) else {
            // A transfer failure should not stop video. Retry with a fresh pool.
            *slot = None;
            return Some(Owned(CFRetain(source)));
        };
        let t = slot.as_mut()?;
        if has_previous
            && t.guard
                .hold(crop, || with_luma(result.0, blank_strip).unwrap_or(false))
        {
            return None;
        }
        Some(result)
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn incomplete_top_edge_is_held_once_without_affecting_dark_apps() {
        let mut guard = Guard::default();
        assert!(!blank_strip(80, 60, &|_, _| 0));
        assert!(!blank_strip(80, 60, &|x, y| if y < 10 && x < 45 {
            0
        } else {
            108
        }));
        assert!(blank_strip(80, 60, &|_, y| if y < 10 { 0 } else { 108 }));
        assert!(guard.hold([1.; 4], || true));
        assert!(!guard.hold([2.; 4], || true));
        assert!(!guard.hold([2.; 4], || false));
        assert!(guard.hold([2.; 4], || true));
        assert!(!guard.hold([2.; 4], || panic!(
            "steady geometry should not inspect pixels"
        )));
        assert!(!guard.hold([3.; 4], || false));
        assert!(guard.hold([4.; 4], || true));
    }
    #[test]
    fn capture_bounds() {
        assert_eq!(aperture(r(0., 0., 680., 420.), 2., 1360., 840.), None);
        assert_eq!(
            aperture(r(0., 0., 319.9, 420.), 2., 1360., 840.),
            Some([638., 840., -361., 0.])
        );
        assert_eq!(
            aperture(r(0., 0., 680., 310.), 2., 1360., 840.),
            Some([1360., 620., 0., -110.])
        );
        assert!(aperture(r(0., 0., 820., 250.), 2., 1360., 840.).is_none());
        assert!(aperture(r(0., 0., 0., 120.), f64::NAN, 1360., 840.).is_none());
    }
}
