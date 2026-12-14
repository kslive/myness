//! Independent, size-bounded frames for WebViews without hardware WebCodecs.
use myness::{apple::*, invalid, media::DecodedImage};
use objc2::{class, msg_send, rc::autoreleasepool};
use objc2_core_foundation::CGAffineTransform;
use objc2_foundation::NSData;
use std::io;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGColorSpaceCreateWithName(name: Ptr) -> Ptr;
    static kCGColorSpaceSRGB: Ptr;
}
#[link(name = "ImageIO", kind = "framework")]
extern "C" {
    static kCGImageDestinationLossyCompressionQuality: Ptr;
}
#[link(name = "CoreImage", kind = "framework")]
extern "C" {
    static kCIContextCacheIntermediates: P;
}
pub const PRESETS: [(u32, u32, u32); 3] = [(704, 53, 5), (1088, 69, 9), (1600, 81, 11)];

pub struct Jpeg {
    ctx: R,
    space: Owned,
}
impl Jpeg {
    pub fn new() -> io::Result<Self> {
        autoreleasepool(|_| unsafe {
            let space = Owned(CGColorSpaceCreateWithName(kCGColorSpaceSRGB));
            if space.0.is_null() {
                return Err(invalid("Color space"));
            }
            let opts: R = msg_send![class!(NSDictionary),dictionaryWithObject:kCFBooleanFalse.cast::<O>(),forKey:kCIContextCacheIntermediates];
            let ctx: Option<R> = msg_send![class!(CIContext),contextWithOptions:&*opts];
            Ok(Self {
                ctx: ctx.ok_or_else(|| invalid("Core Image"))?,
                space,
            })
        })
    }
    pub fn encode(&self, image: &DecodedImage, level: usize) -> io::Result<Vec<u8>> {
        autoreleasepool(|_| unsafe {
            let src: Option<R> = msg_send![class!(CIImage),imageWithCVPixelBuffer:image.buffer()];
            let src = src.ok_or_else(|| invalid("Video pixel buffer"))?;
            let (w, h) = image.size();
            let (width, q, _) = PRESETS[level];
            let mut size = w.min(width) as f64;
            let mut quality = f64::from(q) / 100.;
            for _ in 0..4 {
                let k = size / f64::from(w);
                let scale = CGAffineTransform {
                    a: k,
                    d: k,
                    ..Default::default()
                };
                let scaled: R = msg_send![&*src,imageByApplyingTransform:scale];
                let cropped: R = msg_send![&*scaled,imageByCroppingToRect:r(0.,0.,size,(f64::from(h)*k).floor())];
                let compression: R = msg_send![class!(NSNumber),numberWithDouble:quality];
                let options: R = msg_send![class!(NSDictionary),dictionaryWithObject:&*compression,forKey:kCGImageDestinationLossyCompressionQuality.cast::<O>()];
                let data: Option<objc2::rc::Retained<NSData>> = msg_send![&*self.ctx,JPEGRepresentationOfImage:&*cropped,colorSpace:self.space.0,options:&*options];
                if let Some(data) = data.filter(|b| (1..=350_000).contains(&b.len())) {
                    return Ok(data.to_vec());
                }
                size = (size * 0.78).floor();
                quality *= 0.78;
            }
            Err(invalid("JPEG limit"))
        })
    }
}
