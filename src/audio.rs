//! Release audio as short 48-kHz stereo PCM blocks. No microphone, global mix,
//! loopback driver, or modification of the remote Mac's output device.
use crate::{apple::*, media::*, wire::*};
use std::{ptr::null_mut as null, sync::Mutex};
#[repr(C)]
struct Format {
    rate: f64,
    id: u32,
    flags: u32,
    packet: u32,
    frames: u32,
    frame: u32,
    channels: u32,
    bits: u32,
    reserved: u32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Plane {
    channels: u32,
    bytes: u32,
    ptr: Ptr,
}
#[repr(C)]
struct List {
    count: u32,
    buffers: [Plane; 2],
}
#[repr(C)]
struct Buffer {
    capacity: u32,
    bytes: Ptr,
    used: u32,
}
#[link(name = "AudioToolbox", kind = "framework")]
extern "C" {
    fn AudioQueueNewOutput(
        format: *const Format,
        cb: unsafe extern "C" fn(Ptr, Ptr, *mut Buffer),
        ctx: Ptr,
        loopref: Ptr,
        mode: Ptr,
        flags: u32,
        q: *mut Ptr,
    ) -> i32;
    fn AudioQueueAllocateBuffer(q: Ptr, n: u32, b: *mut *mut Buffer) -> i32;
    fn AudioQueueEnqueueBuffer(q: Ptr, b: *mut Buffer, n: u32, packets: Ptr) -> i32;
    fn AudioQueueStart(q: Ptr, ts: Ptr) -> i32;
    fn AudioQueueDispose(q: Ptr, immediate: u8) -> i32;
    fn CMAudioFormatDescriptionGetStreamBasicDescription(f: Ptr) -> *const Format;
    fn CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(
        s: Ptr,
        n: *mut usize,
        data: *mut List,
        size: usize,
        a: Ptr,
        b: Ptr,
        flags: u32,
        block: *mut Ptr,
    ) -> i32;
}
/// # Safety
/// Caller owns a valid ScreenCaptureKit audio sample for the duration of this call.
pub unsafe fn send(sample: Ptr, out: &Out) {
    let desc = CMSampleBufferGetFormatDescription(sample);
    if desc.is_null() {
        return;
    }
    let fmt = CMAudioFormatDescriptionGetStreamBasicDescription(desc);
    if fmt.is_null() {
        return;
    }
    let f = &*fmt;
    if f.rate != 48000.
        || f.id != u32::from_be_bytes(*b"lpcm")
        || f.bits != 32
        || f.flags & 1 == 0
        || !(1..=2).contains(&f.channels)
    {
        return;
    }
    let mut list = List {
        count: 0,
        buffers: [Plane {
            channels: 0,
            bytes: 0,
            ptr: null(),
        }; 2],
    };
    let mut block = Owned(null());
    if CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(
        sample,
        null(),
        &mut list,
        std::mem::size_of::<List>(),
        null(),
        null(),
        1,
        &mut block.0,
    ) != 0
    {
        return;
    }
    let frames = CMSampleBufferGetNumSamples(sample) as usize;
    if !(1..=8192).contains(&frames) || !(1..=2).contains(&list.count) {
        return;
    }
    for b in &list.buffers[..list.count as usize] {
        if b.ptr.is_null()
            || !(1..=2).contains(&b.channels)
            || (b.bytes as usize) < frames * b.channels as usize * 4
        {
            return;
        }
    }
    let mut v = Vec::with_capacity(frames * 4);
    for i in 0..frames {
        for ch in 0..2 {
            let b = list.buffers[ch.min(list.count as usize - 1)];
            let idx = i * b.channels as usize + ch.min(b.channels as usize - 1);
            let x = b.ptr.cast::<f32>().add(idx).read_unaligned();
            let sample = (x.clamp(-1., 1.) * i16::MAX as f32) as i16;
            v.extend_from_slice(&sample.to_le_bytes());
        }
    }
    let _ = out.try_packet(Packet(AUDIO, v));
}
struct Buffers(Mutex<Vec<usize>>);
unsafe extern "C" fn recycled(ctx: Ptr, _: Ptr, buffer: *mut Buffer) {
    if let Ok(mut free) = (&*ctx.cast::<Buffers>()).0.lock() {
        free.push(buffer as usize)
    }
}
pub struct Player {
    queue: Ptr,
    pool: Box<Buffers>,
    started: bool,
}
impl Player {
    pub fn new() -> Option<Self> {
        unsafe {
            let format = Format {
                rate: 48000.,
                id: u32::from_be_bytes(*b"lpcm"),
                flags: 4 | 8,
                packet: 4,
                frames: 1,
                frame: 4,
                channels: 2,
                bits: 16,
                reserved: 0,
            };
            let mut pool = Box::new(Buffers(Mutex::new(Vec::new())));
            let mut queue = null();
            if AudioQueueNewOutput(
                &format,
                recycled,
                (&mut *pool as *mut Buffers).cast(),
                null(),
                null(),
                0,
                &mut queue,
            ) != 0
            {
                return None;
            }
            let mut this = Self {
                queue,
                pool,
                started: false,
            };
            for _ in 0..6 {
                let mut b = null();
                if AudioQueueAllocateBuffer(queue, 32768, &mut b) != 0 {
                    return None;
                }
                this.pool.0.get_mut().ok()?.push(b as usize);
            }
            Some(this)
        }
    }
    pub fn play(&mut self, bytes: &[u8]) {
        unsafe {
            if bytes.is_empty() || bytes.len() > 32768 || !bytes.len().is_multiple_of(4) {
                return;
            }
            let Some(v) = self.pool.0.lock().ok().and_then(|mut free| free.pop()) else {
                return;
            };
            let b = v as *mut Buffer;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), (*b).bytes.cast(), bytes.len());
            (*b).used = bytes.len() as _;
            if AudioQueueEnqueueBuffer(self.queue, b, 0, null()) != 0 {
                if let Ok(mut free) = self.pool.0.lock() {
                    free.push(v)
                }
            } else if !self.started {
                self.started = AudioQueueStart(self.queue, null()) == 0
            }
        }
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        unsafe {
            AudioQueueDispose(self.queue, 1);
        }
    }
}
