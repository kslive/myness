//! Render all macOS icon sizes from the same vector paths as the live mark.
use myness::{apple::*, paint::*};
use objc2::{class, msg_send, MainThreadMarker};
use objc2_app_kit::NSApplication;
use std::{fs, io, path::PathBuf, process::Command};

fn icon(size: usize, t: f64) -> io::Result<Vec<u8>> {
    draw_png(size, size, || {
        let side = size as f64;
        unsafe {
            let tx: R = msg_send![class!(NSAffineTransform), transform];
            let _: () = msg_send![&*tx,translateXBy:0.0f64,yBy:side];
            let _: () = msg_send![&*tx,scaleXBy:side/1024.,yBy:-side/1024.];
            let _: () = msg_send![&*tx, concat];
        }
        let bg = r(0., 0., 1024., 1024.);
        gradient(&path(bg, 222.), &[0x1e1e27, 0x101014, 0x0b0b0e], 64.);
        clip(bg, 222.);
        glow(435., 476., 423., 0x8e72ff, 0.10);
        let width = if size < 48 { 602. } else { 548. };
        brand(r(512. - width / 2., 512. - width / 2., width, width), t);
        restore();
    })
    .ok_or_else(|| io::Error::other("Could not render the application icon"))
}
fn main() -> io::Result<()> {
    let _ = NSApplication::sharedApplication(MainThreadMarker::new().unwrap());
    let dir = PathBuf::from("target/Myness.iconset");
    fs::create_dir_all(&dir)?;
    for size in [16, 32, 128, 256, 512] {
        for factor in [1, 2] {
            let tag = if factor == 1 { "" } else { "@2x" };
            let file = dir.join(format!("icon_{size}x{size}{tag}.png"));
            let bytes = objc2::rc::autoreleasepool(|_| icon(size * factor, 1.))?;
            fs::write(file, bytes)?;
        }
    }
    let status = Command::new("/usr/bin/iconutil")
        .args(["-c", "icns", "-o", "assets/Myness.icns"])
        .arg(dir)
        .status()?;
    if !status.success() {
        return Err(io::Error::other("Could not assemble the icon set"));
    }
    Ok(())
}
