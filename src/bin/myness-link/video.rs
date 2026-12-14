//! Keep only the most recent decoded IOSurface. A slow panel must never stall
//! the Bridge reader, queue a desktop's worth of pixels, or delay input.
use crate::{
    jpeg::{Jpeg, PRESETS},
    Mode,
};
use myness::{
    invalid,
    media::{self, Counters, DecodedImage, Decoder, Display, Encoder},
    now_us,
    wire::{Out, Packet, FRAME, KEY, META},
    Reply,
};
use serde_json::json;
use std::{
    io::{self, Write},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::*},
        mpsc::Receiver,
        Arc, Condvar, Mutex,
    },
    time::{Duration, Instant},
};
const PHOTO: u8 = 3;

// Keep transport loss distinct from a local capture or access failure.
fn capture_error(message: &str) -> io::Error {
    let text = message.to_lowercase();
    let kind = if text.contains("запись экрана")
        || text.contains("прав macos")
        || text.contains("универсальный доступ")
    {
        io::ErrorKind::PermissionDenied
    } else if text.contains("окно закрыто") || text.contains("окно уже закрыто")
    {
        io::ErrorKind::NotFound
    } else {
        io::ErrorKind::InvalidData
    };
    io::Error::from(kind)
}

#[derive(Default)]
pub struct Pipeline {
    latest: Mutex<Option<DecodedImage>>,
    available: Condvar,
    pub counters: Arc<Counters>,
    pub level: AtomicUsize,
    pub rtt: AtomicU64,
    ack: Mutex<u64>,
    applied: Condvar,
    pub frames: AtomicU64,
    pub last_us: AtomicU64,
    pub held: AtomicBool,
    pub checking: AtomicBool,
}
impl Pipeline {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            level: AtomicUsize::new(1),
            ..Default::default()
        })
    }
    pub fn wait_input(&self, stamp: u64, limit: Duration) -> bool {
        let Ok(latest) = self.ack.lock() else {
            return false;
        };
        self.applied
            .wait_timeout_while(latest, limit, |v| *v < stamp)
            .is_ok_and(|(v, _)| *v >= stamp)
    }

    fn pong(&self, t: u64) {
        let end = now_us();
        if t > end {
            return;
        }
        self.rtt.store((end - t).div_ceil(1000), Relaxed);
        if let Ok(mut last) = self.ack.lock() {
            *last = (*last).max(t);
            self.applied.notify_one();
        }
    }
    fn put(&self, image: DecodedImage) {
        if let Ok(mut slot) = self.latest.lock() {
            *slot = Some(image);
            self.available.notify_one();
        }
    }
    fn take(&self, next: Instant) -> io::Result<DecodedImage> {
        let mut slot = self.latest.lock().map_err(|_| invalid("Video lock"))?;
        loop {
            let wait = next.saturating_duration_since(Instant::now());
            if !wait.is_zero() {
                slot = self
                    .available
                    .wait_timeout(slot, wait)
                    .map_err(|_| invalid("Video wait"))?
                    .0;
            } else if let Some(frame) = slot.take() {
                return Ok(frame);
            } else {
                slot = self
                    .available
                    .wait(slot)
                    .map_err(|_| invalid("Video wait"))?;
            }
        }
    }
    pub fn receive(
        self: Arc<Self>,
        mut source: impl std::io::Read,
        out: Out,
        mut guard: Option<(myness::stage::WindowGuard, Out)>,
    ) -> io::Result<()> {
        let sink = self.clone();
        let display = Arc::new(Display {
            sink: Some(Arc::new(move |image| sink.put(image))),
            ..Default::default()
        });
        let mut decoder = Decoder::new(display.clone());
        let mut live = false;
        loop {
            let p = Packet::read(&mut source)?;
            match p.0 {
                META => {
                    let msg = p.parse::<Reply>()?;
                    let msg = if let Some((g, tx)) = guard.as_mut() {
                        let action = g.filter(msg, tx)?;
                        self.checking.store(g.checking(), Release);
                        match action {
                            Some(myness::stage::Event::Data(m)) => m,
                            Some(myness::stage::Event::Shelved) => {
                                self.held.store(true, Release);
                                out.send(&json!({"event":"shelved"}))?;
                                continue;
                            }
                            None => continue,
                        }
                    } else {
                        msg
                    };
                    match msg {
                        Reply::Format {
                            w, h, fps, window, ..
                        } if (window.id == 0) == guard.is_none()
                            && w > 0
                            && h > 0
                            && w <= 4096
                            && h <= 4096 =>
                        {
                            self.held.store(false, Release);
                            self.last_us.store(now_us(), Relaxed);
                            out.send(&json!({"event":"connecting","w":w,"h":h,"fps":fps,"simulator":window.app==myness::SIMULATOR}))?;
                            if !live {
                                live = true;
                                out.send(&json!({"event":"live"}))?;
                            }
                        }
                        Reply::Pong { t } => self.pong(t),
                        Reply::Fail { message } | Reply::Notice { message }
                            if guard.is_some()
                                && message.to_lowercase().contains("окно закрыто") =>
                        {
                            return Err(io::Error::from(io::ErrorKind::NotFound))
                        }
                        // An AX hit can be denied while a different document or a
                        // system sheet is above the target. Preserve the selected
                        // stream, and never retry a click against another window.
                        Reply::Fail { message } if live => {
                            let code = if message.contains("подтверждение macOS") {
                                "confirmation"
                            } else if message.contains("Универсальный доступ")
                                || message.contains("прав macOS")
                            {
                                "denied"
                            } else if message.contains("другое окно") {
                                "covered"
                            } else {
                                "blocked"
                            };
                            out.send(&json!({"event":"notice","code":code}))?;
                        }
                        Reply::Fail { message } | Reply::Notice { message } => {
                            return Err(capture_error(&message))
                        }
                        Reply::End => return Err(io::Error::from(io::ErrorKind::UnexpectedEof)),
                        _ => return Err(invalid("Unexpected reply")),
                    }
                }
                KEY | FRAME => {
                    if guard
                        .as_mut()
                        .is_some_and(|(g, _)| !g.accept_frame(p.0 == KEY))
                    {
                        continue;
                    }
                    if !live {
                        return Err(invalid("Unexpected packet"));
                    }
                    decoder.push(&p.1, p.0 == KEY)?;
                    if display.failed.swap(0, Relaxed) > 0 {
                        self.counters.refresh.store(true, Release);
                    }
                }
                _ => return Err(invalid("Unexpected packet")),
            }
        }
    }
    pub fn encode(&self, mode: Mode, out: Out) -> io::Result<()> {
        let mut avc: Option<Encoder> = None;
        let jpeg = if mode == Mode::Jpeg {
            Some(Jpeg::new()?)
        } else {
            None
        };
        let mut next = Instant::now();
        loop {
            let image = self.take(next)?;
            let level = self.level.load(Acquire);
            let fps = if jpeg.is_some() { PRESETS[level].2 } else { 30 };
            next = Instant::now() + Duration::from_micros(1_000_000 / fps as u64);
            if let Some(jpeg) = &jpeg {
                let bytes = jpeg.encode(&image, level)?;
                // Dropping one independent photo is safe. The next one is complete.
                let _ = out.try_packet(Packet(PHOTO, bytes));
            } else {
                let (w, h) = image.size();
                if avc
                    .as_ref()
                    .is_none_or(|enc| (enc.width, enc.height) != (w, h))
                {
                    if let Some(old) = avc.take() {
                        old.complete()
                    }
                    let bps = (w * h * 2).clamp(1_600_000, 5_800_000) as i32;
                    avc = Some(Encoder::h264(
                        w,
                        h,
                        fps,
                        bps,
                        out.clone(),
                        self.counters.clone(),
                    )?);
                }
                // The frame owns the source PixelBuffer through the whole call.
                unsafe { avc.as_ref().unwrap().encode(image.buffer())? }
            }
        }
    }
    pub fn present(&self, rx: Receiver<Packet>) -> io::Result<()> {
        let mut need_key = true;
        for Packet(kind, bytes) in rx {
            if kind == FRAME && need_key {
                continue;
            }
            let body = if kind == KEY || kind == FRAME {
                media::annex_b_avc(bytes, kind == KEY)?
            } else {
                bytes
            };
            if body.len() > 525_000 {
                need_key = true;
                self.counters.refresh.store(true, Release);
                continue;
            }
            if kind == KEY {
                need_key = false
            }
            write(&mut io::stdout().lock(), kind, &body, now_us())?;
            if kind != META {
                self.frames.fetch_add(1, Relaxed);
                self.last_us.store(now_us(), Relaxed);
            }
        }
        Ok(())
    }
}
pub fn write(to: &mut impl Write, kind: u8, body: &[u8], stamp: u64) -> io::Result<()> {
    let mut header = [0u8; 13];
    header[0] = kind;
    header[1..5].copy_from_slice(&(body.len() as u32).to_be_bytes());
    header[5..].copy_from_slice(&stamp.to_be_bytes());
    to.write_all(&header)?;
    to.write_all(body)?;
    to.flush()
}

#[cfg(test)]
mod tests {
    #[test]
    fn capture_failure_is_not_a_transport_failure() {
        use std::io::ErrorKind::*;
        assert_eq!(
            super::capture_error("Не хватает прав macOS").kind(),
            PermissionDenied
        );
        assert_eq!(
            super::capture_error("Окно уже закрыто или скрыто").kind(),
            NotFound
        );
        assert_eq!(
            super::capture_error("Окно эмулятора скрыто").kind(),
            InvalidData
        );
    }
    #[test]
    fn ordered_acknowledgements_cannot_satisfy_future_barriers() {
        let pipe = super::Pipeline::new();
        let zero = std::time::Duration::ZERO;
        let start = super::now_us();
        let end = start + 1;
        assert!(!pipe.wait_input(end, zero));
        pipe.pong(start);
        assert!(!pipe.wait_input(end, zero));
        pipe.pong(u64::MAX);
        assert!(!pipe.wait_input(end, zero));
        while super::now_us() < end {
            std::hint::spin_loop();
        }
        pipe.pong(end);
        pipe.pong(start);
        assert!(pipe.wait_input(end, zero));
    }
    #[test]
    fn header() {
        let mut b = Vec::new();
        super::write(&mut b, 3, b"abc", 0x0102030405060708).unwrap();
        assert_eq!(&b[..], &[3, 0, 0, 0, 3, 1, 2, 3, 4, 5, 6, 7, 8, 97, 98, 99]);
    }
}
