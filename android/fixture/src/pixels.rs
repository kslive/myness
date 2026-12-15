// Test pixels from examples/codec.rs. No screen capture.
use super::*;
#[link(name = "CoreVideo", kind = "framework")]
extern "C" {
    fn CVPixelBufferCreate(a: Ptr, w: usize, h: usize, fmt: u32, attr: Ptr, pb: *mut Ptr) -> i32;
    fn CVPixelBufferLockBaseAddress(pb: Ptr, flags: usize) -> i32;
    fn CVPixelBufferUnlockBaseAddress(pb: Ptr, flags: usize) -> i32;
    fn CVPixelBufferGetBytesPerRowOfPlane(pb: Ptr, idx: usize) -> usize;
    fn CVPixelBufferGetBaseAddressOfPlane(pb: Ptr, idx: usize) -> Ptr;
}
pub(super) fn draw(w: u32, h: u32, frame: u32, black: bool, marker: Option<bool>) -> Owned {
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
                if black {
                    row.fill(if plane == 0 { 16 } else { 128 });
                    continue;
                }
                row.fill(if plane == 0 {
                    (i % 181) as u8 + 20
                } else {
                    128
                });
                let x = (frame * 12) % (w - 130);
                row[x as usize..x as usize + 128].fill(210);
                // Only the synthetic echo test has a marker. A primary press
                // toggles its colour while the surrounding scene keeps moving.
                if let Some(lit) = marker {
                    if i.abs_diff(count / 2) < count / 10 {
                        let mid = w as usize / 2;
                        let radius = mid / 5;
                        row[mid - radius..mid + radius].fill(if plane == 0 {
                            if lit {
                                225
                            } else {
                                40
                            }
                        } else {
                            128
                        });
                    }
                }
            }
        }
        CVPixelBufferUnlockBaseAddress(image.0, 0);
        image
    }
}
