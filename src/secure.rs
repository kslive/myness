//! Noise XX with a distinct key per installation. Before application packets are allowed,
//! verify the stored 32-byte public key, or compare the transcript on both screens.
//! Each direction has its own sequential counter. Connection loss discards all state.
use crate::{invalid, peers::*};
use snow::{params::NoiseParams, Builder, StatelessTransportState};
use std::{
    io::{self, Read, Write},
    net::TcpStream,
    sync::Arc,
    time::Duration,
};
const RECORD: usize = 60 * 1024;
const REFUSED: u8 = 0;
const KNOWN: u8 = 1;
const VERIFY: u8 = 2;
fn err(_: snow::Error) -> io::Error {
    invalid("Не удалось подтвердить соединение")
}
pub(crate) fn builder<'a>() -> io::Result<Builder<'a>> {
    let params: NoiseParams = "Noise_XX_25519_AESGCM_SHA256".parse().map_err(err)?;
    Builder::new(params)
        .prologue(b"Myness encrypted window link v2")
        .map_err(err)
}
pub struct Reader {
    noise: Arc<StatelessTransportState>,
    socket: TcpStream,
    nonce: u64,
    buf: Vec<u8>,
    clear: Vec<u8>,
    off: usize,
    n: usize,
}
pub struct Writer {
    noise: Arc<StatelessTransportState>,
    socket: TcpStream,
    nonce: u64,
    buf: Vec<u8>,
    clear: Vec<u8>,
}
impl Read for Reader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        if self.off == self.n {
            let mut size = [0; 2];
            self.socket.read_exact(&mut size)?;
            let n = u16::from_be_bytes(size) as usize;
            if !(17..=RECORD + 16).contains(&n) {
                return Err(invalid("Неверная запись"));
            }
            self.socket.read_exact(&mut self.buf[..n])?;
            self.n = self
                .noise
                .read_message(self.nonce, &self.buf[..n], &mut self.clear)
                .map_err(err)?;
            self.nonce = self
                .nonce
                .checked_add(1)
                .ok_or_else(|| invalid("Сеанс завершён"))?;
            self.off = 0;
        }
        let count = (self.n - self.off).min(out.len());
        out[..count].copy_from_slice(&self.clear[self.off..self.off + count]);
        self.off += count;
        Ok(count)
    }
}
impl Write for Writer {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let count = b.len().min(RECORD - self.clear.len());
        self.clear.extend_from_slice(&b[..count]);
        if self.clear.len() == RECORD {
            self.flush()?
        }
        Ok(count)
    }
    fn flush(&mut self) -> io::Result<()> {
        if self.clear.is_empty() {
            return Ok(());
        }
        let n = self
            .noise
            .write_message(self.nonce, &self.clear, &mut self.buf[2..])
            .map_err(err)?;
        self.nonce = self
            .nonce
            .checked_add(1)
            .ok_or_else(|| invalid("Сеанс завершён"))?;
        self.buf[..2].copy_from_slice(&(n as u16).to_be_bytes());
        self.socket.write_all(&self.buf[..n + 2])?;
        self.clear.clear();
        Ok(())
    }
}
pub struct Channel {
    pub read: Reader,
    pub write: Writer,
    pub key: String,
    pub close: TcpStream,
}
impl Channel {
    fn send(&mut self, b: u8) -> io::Result<()> {
        self.write.write_all(&[b])?;
        self.write.flush()
    }
    fn byte(&mut self) -> io::Result<u8> {
        let mut v = [0];
        self.read.read_exact(&mut v)?;
        Ok(v[0])
    }
    fn ready(self) -> io::Result<Self> {
        self.close.set_read_timeout(Some(Duration::from_secs(38)))?;
        self.close.set_write_timeout(Some(Duration::from_secs(9)))?;
        Ok(self)
    }
}
fn handshake(
    mut socket: TcpStream,
    id: &Identity,
    initiator: bool,
) -> io::Result<(Channel, String)> {
    socket.set_nodelay(true)?;
    socket.set_read_timeout(Some(Duration::from_secs(5)))?;
    socket.set_write_timeout(Some(Duration::from_secs(5)))?;
    let b = builder()?
        .local_private_key(id.private.as_ref())
        .map_err(err)?;
    let mut hs = if initiator {
        b.build_initiator()
    } else {
        b.build_responder()
    }
    .map_err(err)?;
    let mut temp = [0; 512];
    for step in 0..3 {
        if (step % 2 == 0) == initiator {
            let n = hs.write_message(&[], &mut temp[2..]).map_err(err)?;
            temp[..2].copy_from_slice(&(n as u16).to_be_bytes());
            socket.write_all(&temp[..2 + n])?;
        } else {
            let mut size = [0; 2];
            socket.read_exact(&mut size)?;
            let n = u16::from_be_bytes(size) as usize;
            if !(32..=temp.len()).contains(&n) {
                return Err(invalid("Размер рукопожатия"));
            }
            socket.read_exact(&mut temp[..n])?;
            if hs.read_message(&temp[..n], &mut [0; 512]).map_err(err)? != 0 {
                return Err(invalid("Лишние данные"));
            }
        }
    }
    let key = hex(hs.get_remote_static().ok_or_else(|| invalid("Нет ключа"))?);
    if !valid_key(&key) || id.public == key {
        return Err(invalid("Ошибка ключа Мака"));
    }
    let h = hex(&hs.get_handshake_hash()[..6]).to_ascii_uppercase();
    let code = format!("{}  {}  {}", &h[..4], &h[4..8], &h[8..]);
    let noise = Arc::new(hs.into_stateless_transport_mode().map_err(err)?);
    let read = Reader {
        noise: noise.clone(),
        socket: socket.try_clone()?,
        nonce: 0,
        buf: vec![0; RECORD + 16],
        clear: vec![0; RECORD + 16],
        off: 0,
        n: 0,
    };
    let write = Writer {
        noise,
        socket: socket.try_clone()?,
        nonce: 0,
        buf: vec![0; RECORD + 18],
        clear: Vec::with_capacity(RECORD),
    };
    socket.set_read_timeout(Some(Duration::from_secs(100)))?;
    Ok((
        Channel {
            read,
            write,
            key,
            close: socket,
        },
        code,
    ))
}
pub fn server(
    socket: TcpStream,
    id: &Identity,
    known: impl FnOnce(&str) -> bool,
    may_pair: impl FnOnce() -> bool,
    approve: impl FnOnce(&str, &str) -> bool,
    save: impl FnOnce(&str) -> io::Result<()>,
) -> io::Result<Channel> {
    let (mut stream, code) = handshake(socket, id, false)?;
    let paired = known(&stream.key);
    if !paired && !may_pair() {
        stream.send(REFUSED)?;
        return Err(invalid("Сопряжение закрыто"));
    }
    stream.send(if paired { KNOWN } else { VERIFY })?;
    if !paired && !approve(&code, &stream.key) {
        stream.send(REFUSED)?;
        return Err(invalid("Подключение отклонено"));
    }
    if stream.byte()? != KNOWN {
        return Err(invalid("Подключение отклонено"));
    }
    if !paired {
        save(&stream.key)?;
    }
    stream.send(KNOWN)?;
    stream.ready()
}
pub fn client(
    socket: TcpStream,
    id: &Identity,
    expected: &str,
    service_id: &str,
    approve: impl FnOnce(&str) -> bool,
) -> io::Result<Channel> {
    let (mut stream, code) = handshake(socket, id, true)?;
    if !expected.is_empty() && expected != stream.key || pin_id(&stream.key) != service_id {
        return Err(invalid("Ключ этого Мака изменился"));
    }
    let status = stream.byte()?;
    if !matches!(status, KNOWN | VERIFY) {
        return Err(invalid(
            "Открой Myness Bridge на другом Маке и включи сопряжение",
        ));
    }
    if (expected.is_empty() || status == VERIFY) && !approve(&code) {
        stream.send(REFUSED)?;
        return Err(invalid("Подключение отменено"));
    }
    stream.send(KNOWN)?;
    if stream.byte()? != KNOWN {
        return Err(invalid("Подключение не подтверждено"));
    }
    stream.ready()
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::{net::TcpListener, sync::mpsc, thread};
    #[test]
    fn transfers_and_checks_code() {
        let l = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = l.local_addr().unwrap();
        let server_id = Identity::generate().unwrap();
        let id = pin_id(&server_id.public);
        let (tx, rx) = mpsc::channel();
        let worker = thread::spawn(move || {
            let mut s = server(
                l.accept().unwrap().0,
                &server_id,
                |_| false,
                || true,
                |code, _| {
                    tx.send(code.to_owned()).unwrap();
                    true
                },
                |_| Ok(()),
            )
            .unwrap();
            let mut b = vec![0; 172001];
            s.read.read_exact(&mut b).unwrap();
            assert_eq!(b, vec![77; 172001]);
            s.send(255).unwrap()
        });
        let mut s = client(
            TcpStream::connect(addr).unwrap(),
            &Identity::generate().unwrap(),
            "",
            &id,
            |code| code == rx.recv().unwrap(),
        )
        .unwrap();
        s.write.write_all(&vec![77; 172001]).unwrap();
        s.write.flush().unwrap();
        assert_eq!(s.byte().unwrap(), 255);
        worker.join().unwrap()
    }
    #[test]
    fn no_trust_by_discovery() {
        let l = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = l.local_addr().unwrap();
        let sid = Identity::generate().unwrap();
        let id = pin_id(&sid.public);
        let t = thread::spawn(move || {
            server(
                l.accept().unwrap().0,
                &sid,
                |_| false,
                || false,
                |_, _| panic!(),
                |_| panic!(),
            )
            .is_err()
        });
        assert!(client(
            TcpStream::connect(addr).unwrap(),
            &Identity::generate().unwrap(),
            "",
            &id,
            |_| panic!()
        )
        .is_err());
        assert!(t.join().unwrap())
    }
}
