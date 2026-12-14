//! Advertise a throwaway service that only echoes one byte, no access to the computer.
use myness::{discovery::*, peers::*, secure::*};
use std::{
    io::{Read, Write},
    net::TcpStream,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
fn main() {
    let mode = std::env::args().nth(1).unwrap_or_default();
    let mut ids = Vec::new();
    if mode != "browse" {
        let id = Identity::generate().unwrap();
        let name = pin_id(&id.public);
        ids.push(name.clone());
        thread::spawn(move || {
            serve(
                &name,
                "mac",
                || true,
                |s| {
                    if let Ok(mut link) =
                        server(s, &id, |_| true, || false, |_, _| false, |_| unreachable!())
                    {
                        let mut x = [0; 1];
                        if link.read.read_exact(&mut x).is_ok() {
                            let _ = link.write.write_all(&x);
                            let _ = link.write.flush();
                        }
                    }
                },
            )
        });
    }
    if mode == "serve" {
        thread::sleep(Duration::from_secs(30));
        return;
    }
    let (tx, rx) = mpsc::channel();
    browse(tx);
    let now = Instant::now();
    while let Ok(ev) = rx.recv_timeout(Duration::from_secs(10).saturating_sub(now.elapsed())) {
        if let Event::Found(v) = ev {
            if mode == "browse" {
                println!("Bonjour service found · {}", v.kind);
                continue;
            }
            if ids.contains(&v.id) {
                let socket =
                    TcpStream::connect_timeout(&v.addr.into(), Duration::from_secs(2)).unwrap();
                let mut conn =
                    client(socket, &Identity::generate().unwrap(), "", &v.id, |_| true).unwrap();
                conn.write.write_all(b"X").unwrap();
                conn.write.flush().unwrap();
                let mut b = [0];
                conn.read.read_exact(&mut b).unwrap();
                assert_eq!(&b, b"X");
                println!("OK · Bonjour + Noise {:.0}ms", now.elapsed().as_millis());
                return;
            }
        }
    }
    if mode != "browse" {
        eprintln!("timeout · interfaces={}", networks().len());
        std::process::exit(2)
    }
}
