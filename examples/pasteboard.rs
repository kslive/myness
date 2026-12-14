//! Exercise the real Cocoa APIs without reading or overwriting the user's clipboard.
use base64::{engine::general_purpose::STANDARD, Engine};
use myness::{apple::ns, clipboard::*, Clip};
use objc2::msg_send;
use objc2_app_kit::NSPasteboard;

fn main() {
    objc2::rc::autoreleasepool(|_| {
        let board = NSPasteboard::pasteboardWithUniqueName();
        let text = "Window 1 · Привет 👋\n文字";
        assert!(write_to(&board, Clip::Text { value: text.into() }));
        assert!(!write_to(
            &board,
            Clip::Text {
                value: "x".repeat(MAX_TEXT + 1)
            }
        ));
        assert!(!write_to(
            &board,
            Clip::Png {
                value: STANDARD.encode(b"invalid image")
            }
        ));
        assert!(matches!(read_from(&board),Ok(Item::Content(Clip::Text{value})) if value==text));
        for kind in [
            "org.nspasteboard.ConcealedType",
            "org.nspasteboard.TransientType",
        ] {
            assert!(write_to(&board, Clip::Text { value: text.into() }));
            assert!(board.setString_forType(&ns("1"), &ns(kind)));
            assert!(read_from(&board).is_err());
        }
        let png="iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
        assert!(write_to(&board, Clip::Png { value: png.into() }));
        assert!(matches!(read_from(&board),Ok(Item::Content(Clip::Png{value})) if value==png));
        board.clearContents();
        unsafe {
            let _: () = msg_send![&*board, releaseGlobally];
        }
        println!("Private pasteboard: Unicode, PNG, protected types, rejected oversized and malformed inputs");
    })
}
