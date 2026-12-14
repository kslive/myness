//! End-to-end test of the actual hardware codec with generated moving pixels only.
use myness::{apple::*, media::*, wire::*};
use std::sync::{atomic::Ordering::*, Arc};
use std::{
    io,
    ptr::null_mut,
    thread,
    time::{Duration, Instant},
};
#[link(name = "CoreVideo", kind = "framework")]
extern "C" {
    fn CVPixelBufferCreate(a: Ptr, w: usize, h: usize, fmt: u32, attr: Ptr, pb: *mut Ptr) -> i32;
    fn CVPixelBufferLockBaseAddress(pb: Ptr, flags: usize) -> i32;
    fn CVPixelBufferUnlockBaseAddress(pb: Ptr, flags: usize) -> i32;
    fn CVPixelBufferGetBytesPerRowOfPlane(pb: Ptr, idx: usize) -> usize;
    fn CVPixelBufferGetBaseAddressOfPlane(pb: Ptr, idx: usize) -> Ptr;
}
fn draw(w: u32, h: u32, frame: u32) -> Owned {
    unsafe {
        let mut image = Owned(null_mut());
        assert_eq!(
            CVPixelBufferCreate(
                null_mut(),
                w as usize,
                h as usize,
                NV12,
                null_mut(),
                &mut image.0
            ),
            0
        );
        assert_eq!(CVPixelBufferLockBaseAddress(image.0, 0), 0);
        for plane in 0..2 {
            let stride = CVPixelBufferGetBytesPerRowOfPlane(image.0, plane);
            let count = (h as usize) >> plane;
            let bytes = std::slice::from_raw_parts_mut(
                CVPixelBufferGetBaseAddressOfPlane(image.0, plane).cast::<u8>(),
                count * stride,
            );
            for (i, row) in bytes.chunks_exact_mut(stride).enumerate() {
                row.fill(if plane == 0 {
                    (i % 181) as u8 + 20
                } else {
                    128
                });
                let x = (frame * 12) % (w - 130);
                row[x as usize..x as usize + 128].fill(210);
            }
        }
        CVPixelBufferUnlockBaseAddress(image.0, 0);
        image
    }
}
fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args()
        .skip(1)
        .map(|s| s.parse::<u32>().unwrap())
        .collect();
    let (w, h, frames) = if args.len() == 3 {
        (args[0], args[1], args[2])
    } else {
        (1920, 1200, 90)
    };
    let display = Arc::new(Display::default());
    let d = display.clone();
    let stats = Arc::new(Counters::default());
    let (out, rx) = Out::new(8);
    let decode = thread::spawn(move || -> io::Result<()> {
        let mut dec = Decoder::new(d);
        for Packet(k, bytes) in rx {
            dec.push(&bytes, k == KEY)?
        }
        dec.drain();
        Ok(())
    });
    let started = Instant::now();
    let (codec, hw) = objc2::rc::autoreleasepool(|_| -> io::Result<_> {
        let enc = Encoder::new(w, h, 60, 14_000_000, out, stats.clone())?;
        let epoch = Instant::now();
        for n in 0..frames {
            let target = epoch + Duration::from_secs_f64(n as f64 / 60.);
            thread::sleep(target.saturating_duration_since(Instant::now()));
            let image = draw(w, h, n);
            unsafe { enc.encode(image.0) }?;
        }
        enc.complete();
        Ok((enc.codec(), enc.hardware))
    })?;
    decode.join().unwrap()?;
    let elapsed = started.elapsed();
    let count = display.frames.load(Acquire);
    println!("{}x{} {} hwEncode={} hwDecode={} input={} encoded={} decoded={} skipped={} elapsed={:.2}s avgEncode={}us avgDecode={}us",w,h,codec,hw,display.hardware.load(Acquire),frames,stats.encoded.load(Acquire),count,stats.dropped.load(Acquire),elapsed.as_secs_f64(),stats.total_latency.load(Acquire)/count.max(1),display.elapsed.load(Acquire)/count.max(1));
    assert!(hw && display.hardware.load(Acquire));
    assert!(count == frames as u64 && display.failed.load(Acquire) == 0);
    Ok(())
}
