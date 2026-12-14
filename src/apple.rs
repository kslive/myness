//! Small, audited adapters for the Cocoa types shared by the client and bridge.
//! All AppKit drawing and workspace access runs on the main queue.
use objc2::{
    class, msg_send,
    rc::{Allocated, Retained},
    runtime::AnyObject,
};
use objc2_foundation::{NSData, NSPoint, NSRect, NSSize, NSString};
use std::ffi::c_void;
pub type O = AnyObject;
pub type R = Retained<O>;
pub type Ptr = *mut c_void;
pub type P = *mut O;
pub fn ns(s: &str) -> Retained<NSString> {
    NSString::from_str(s)
}
pub fn s(x: f64, y: f64) -> NSSize {
    NSSize::new(x, y)
}
pub fn p(x: f64, y: f64) -> NSPoint {
    NSPoint::new(x, y)
}
pub fn r(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(p(x, y), s(w, h))
}
pub fn nil() -> P {
    std::ptr::null_mut()
}
#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    pub fn CGPreflightScreenCaptureAccess() -> bool;
    pub fn CGRequestScreenCaptureAccess() -> bool;
    pub fn CGPreflightPostEventAccess() -> bool;
    pub fn CGRequestPostEventAccess() -> bool;
    pub fn AXIsProcessTrusted() -> bool;
    pub fn CGWindowListCopyWindowInfo(option: u32, relative: u32) -> P;
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    pub fn CFRelease(v: Ptr);
    pub fn CFRetain(v: Ptr) -> Ptr;
    pub fn CFDictionarySetValue(d: Ptr, k: Ptr, v: Ptr);
    pub fn CFArrayGetValueAtIndex(a: Ptr, i: isize) -> Ptr;
    pub fn CFArrayGetCount(a: Ptr) -> isize;
    pub fn CFDictionaryGetValue(d: Ptr, k: Ptr) -> Ptr;
    pub static kCFBooleanTrue: Ptr;
    pub static kCFBooleanFalse: Ptr;
}
pub struct Owned(pub Ptr);
impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) }
        }
    }
}
pub fn access() -> crate::Permissions {
    unsafe {
        crate::Permissions {
            capture: CGPreflightScreenCaptureAccess(),
            control: AXIsProcessTrusted() && CGPreflightPostEventAccess(),
        }
    }
}
pub fn obj_string(obj: &O, key: &str) -> String {
    unsafe {
        let value: Option<Retained<O>> = msg_send![obj,objectForKey:&*ns(key)];
        value
            .and_then(|s| s.downcast::<NSString>().ok())
            .map(|s| s.to_string())
            .unwrap_or_default()
    }
}
pub fn number(obj: &O, key: &str) -> f64 {
    unsafe {
        let val: Option<R> = msg_send![obj,objectForKey:&*ns(key)];
        val.map(|v| msg_send![&*v, doubleValue]).unwrap_or_default()
    }
}
#[link(name = "AppKit", kind = "framework")]
extern "C" {
    static NSDeviceRGBColorSpace: *const NSString;
}
/// Render directly into a small image, avoiding a multi-megabyte TIFF of every icon.
pub fn png(image: &O, width: usize, height: usize) -> Option<Vec<u8>> {
    draw_png(width, height, || unsafe {
        let _: () = msg_send![image,drawInRect:r(0.,0.,width as f64,height as f64), fromRect:r(0.,0.,0.,0.), operation:1usize, fraction:1.0f64];
    })
}
pub fn draw_png(width: usize, height: usize, draw: impl FnOnce()) -> Option<Vec<u8>> {
    unsafe {
        let a: Allocated<O> = msg_send![class!(NSBitmapImageRep), alloc];
        let planes: *mut *mut u8 = std::ptr::null_mut();
        let rep: Option<R> = msg_send![a,initWithBitmapDataPlanes:planes, pixelsWide:width as isize, pixelsHigh:height as isize, bitsPerSample:8isize, samplesPerPixel:4isize, hasAlpha:true, isPlanar:false, colorSpaceName:NSDeviceRGBColorSpace, bytesPerRow:0isize, bitsPerPixel:0isize];
        let rep = rep?;
        let ctx: Option<R> =
            msg_send![class!(NSGraphicsContext),graphicsContextWithBitmapImageRep:&*rep];
        let ctx = ctx?;
        let _: () = msg_send![class!(NSGraphicsContext), saveGraphicsState];
        let _: () = msg_send![class!(NSGraphicsContext),setCurrentContext:&*ctx];
        let _: () = msg_send![&*ctx,setImageInterpolation:3usize];
        draw();
        let _: () = msg_send![class!(NSGraphicsContext), restoreGraphicsState];
        encode_png(&rep)
    }
}
pub fn encode_png(rep: &O) -> Option<Vec<u8>> {
    unsafe {
        let props: R = msg_send![class!(NSDictionary), dictionary];
        let data: Option<Retained<NSData>> =
            msg_send![rep,representationUsingType:4usize, properties:&*props];
        data.map(|d| d.to_vec())
    }
}
pub fn image_from_data(bytes: Vec<u8>) -> Option<R> {
    unsafe {
        let a: Allocated<O> = msg_send![class!(NSImage), alloc];
        let d = NSData::from_vec(bytes);
        msg_send![a,initWithData:&*d]
    }
}
pub fn location() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var_os("HOME").expect("home"))
}
pub fn only_main() {
    assert!(
        objc2::MainThreadMarker::new().is_some(),
        "main thread required"
    )
}
