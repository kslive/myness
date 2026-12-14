//! The general pasteboard is only sampled on a user copy/paste gesture.
//! Do not monitor clipboard history or replicate it to all connected devices.
use crate::{apple::*, invalid, main_sync, Clip};
use base64::{engine::general_purpose::STANDARD, Engine};
use objc2::msg_send;
use objc2_app_kit::*;
use objc2_foundation::{NSData, NSURL};
use std::{io, path::PathBuf};
pub const MAX_TEXT: usize = 1024 * 1024;
const MAX_PNG: usize = 6 * 1024 * 1024;
pub enum Item {
    Content(Clip),
    File(PathBuf),
}
pub fn generation() -> isize {
    main_sync(|| NSPasteboard::generalPasteboard().changeCount())
}
pub fn read() -> io::Result<Item> {
    main_sync(|| read_from(&NSPasteboard::generalPasteboard()))
}
pub fn read_from(board: &NSPasteboard) -> io::Result<Item> {
    unsafe {
        if let Some(types) = board.types() {
            if types.iter().any(|t| {
                matches!(
                    t.to_string().as_str(),
                    "org.nspasteboard.ConcealedType" | "org.nspasteboard.TransientType"
                )
            }) {
                return Err(invalid("Буфер помечен как конфиденциальный"));
            }
        }
        if let Some(src) = board.stringForType(NSPasteboardTypeFileURL) {
            if let Some(url) = NSURL::URLWithString(&src) {
                if url.isFileURL() {
                    if let Some(path) = url.path() {
                        return Ok(Item::File(PathBuf::from(path.to_string())));
                    }
                }
            }
        }
        if let Some(text) = board.stringForType(NSPasteboardTypeString) {
            let s = text.to_string();
            if s.len() > MAX_TEXT {
                return Err(invalid("Текст больше 1 МБ"));
            }
            return Ok(Item::Content(Clip::Text { value: s }));
        }
        if let Some(png) = board.dataForType(NSPasteboardTypePNG) {
            if png.length() <= MAX_PNG {
                return Ok(Item::Content(Clip::Png {
                    value: STANDARD.encode(png.to_vec()),
                }));
            }
        }
        if let Some(tiff) = board.dataForType(NSPasteboardTypeTIFF) {
            if tiff.length() <= 36 * 1024 * 1024 {
                let rep: Option<R> =
                    msg_send![objc2::class!(NSBitmapImageRep),imageRepWithData:&*tiff];
                if let Some(bytes) = rep
                    .and_then(|r| encode_png(&r))
                    .filter(|p| p.len() <= MAX_PNG)
                {
                    return Ok(Item::Content(Clip::Png {
                        value: STANDARD.encode(bytes),
                    }));
                }
            }
        }
        Err(invalid("Скопируй текст, изображение до 6 МБ или один файл"))
    }
}
pub fn write(data: Clip) -> bool {
    main_sync(move || write_to(&NSPasteboard::generalPasteboard(), data))
}
pub fn write_to(b: &NSPasteboard, data: Clip) -> bool {
    unsafe {
        match data {
            Clip::Text { value } if value.len() <= MAX_TEXT => {
                b.clearContents();
                b.setString_forType(&ns(&value), NSPasteboardTypeString)
            }
            Clip::Png { value } => {
                if let Ok(bytes) = STANDARD.decode(value) {
                    if bytes.len() > MAX_PNG || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                        return false;
                    }
                    b.clearContents();
                    b.setData_forType(Some(&NSData::from_vec(bytes)), NSPasteboardTypePNG)
                } else {
                    false
                }
            }
            _ => false,
        }
    }
}
pub fn file(path: PathBuf) -> bool {
    main_sync(move || unsafe {
        let url = NSURL::fileURLWithPath(&ns(&path.to_string_lossy()));
        let b = NSPasteboard::generalPasteboard();
        b.clearContents();
        b.setString_forType(
            &url.absoluteString().unwrap_or_else(|| ns("")),
            NSPasteboardTypeFileURL,
        )
    })
}
