use crate::invalid;
use serde::{de::DeserializeOwned, Serialize};
use std::{
    io::{self, Read, Write},
    sync::mpsc::{self, Receiver, SyncSender, TrySendError},
};
pub const META: u8 = 0;
pub const KEY: u8 = 1;
pub const FRAME: u8 = 2;
pub const AUDIO: u8 = 3;
pub const FILE: u8 = 4;
pub const BLOCK: usize = 64 * 1024;
const MAX: usize = 12 * 1024 * 1024;

#[derive(Debug)]
pub struct Packet(pub u8, pub Vec<u8>);
impl Packet {
    pub fn json(msg: &impl Serialize) -> io::Result<Self> {
        Ok(Self(META, serde_json::to_vec(msg)?))
    }
    pub fn read(r: &mut impl Read) -> io::Result<Self> {
        let mut h = [0; 5];
        r.read_exact(&mut h)?;
        let len = u32::from_be_bytes(h[1..5].try_into().unwrap()) as usize;
        let max = match h[0] {
            FILE | AUDIO => BLOCK,
            META | KEY | FRAME => MAX,
            _ => 0,
        };
        if len == 0 || len > max {
            return Err(invalid("Некорректный размер пакета"));
        }
        let mut d = vec![0; len];
        r.read_exact(&mut d)?;
        Ok(Self(h[0], d))
    }
    pub fn parse<T: DeserializeOwned>(&self) -> io::Result<T> {
        if self.0 != META {
            return Err(invalid("Ожидалась команда"));
        }
        Ok(serde_json::from_slice(&self.1)?)
    }
    pub fn write(&self, w: &mut impl Write) -> io::Result<()> {
        if self.1.is_empty() || self.1.len() > MAX {
            return Err(invalid("Слишком большой пакет"));
        }
        let n = (self.1.len() as u32).to_be_bytes();
        w.write_all(&[self.0, n[0], n[1], n[2], n[3]])?;
        w.write_all(&self.1)?;
        w.flush()
    }
}
#[derive(Clone)]
pub struct Out(pub SyncSender<Packet>);
impl Out {
    pub fn new(max: usize) -> (Self, Receiver<Packet>) {
        let (tx, rx) = mpsc::sync_channel(max);
        (Self(tx), rx)
    }
    pub fn send(&self, m: &impl Serialize) -> io::Result<()> {
        self.0
            .send(Packet::json(m)?)
            .map_err(|_| io::ErrorKind::BrokenPipe.into())
    }
    pub fn try_packet(&self, p: Packet) -> Result<(), TrySendError<Packet>> {
        self.0.try_send(p)
    }
    pub fn push(&self, p: Packet) -> io::Result<()> {
        self.0.send(p).map_err(|_| io::ErrorKind::BrokenPipe.into())
    }
}
pub fn writer(rx: Receiver<Packet>, mut w: impl Write) -> io::Result<()> {
    for p in rx {
        p.write(&mut w)?
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn limits() {
        for d in [
            [0, 0xff, 0xff, 0xff, 0xff],
            [5, 0, 0, 0, 1],
            [4, 0, 1, 0, 1],
            [0, 0, 0, 0, 0],
        ] {
            assert_eq!(
                Packet::read(&mut &d[..]).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            )
        }
        let mut v = vec![];
        Packet::json(&"Пример передачи")
            .unwrap()
            .write(&mut v)
            .unwrap();
        assert_eq!(
            Packet::read(&mut &v[..])
                .unwrap()
                .parse::<String>()
                .unwrap(),
            "Пример передачи"
        );
    }
}
