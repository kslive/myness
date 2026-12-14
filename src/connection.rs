//! Both endpoints speak the same bounded packet format. A peer can only
//! enter here after Noise authentication or a verified local socket pair.
use crate::secure;
use std::{
    io::{self, Read, Write},
    net::{Shutdown, TcpStream},
    os::unix::net::UnixStream,
    time::Duration,
};
pub type Writer = Box<dyn Write + Send>;
pub struct Connection {
    pub read: Box<dyn Read + Send>,
    pub write: Writer,
    pub close: Stop,
}
pub enum Stop {
    Network(TcpStream),
    Local(UnixStream),
}
impl Stop {
    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(match self {
            Self::Network(s) => Self::Network(s.try_clone()?),
            Self::Local(s) => Self::Local(s.try_clone()?),
        })
    }
    pub fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        match self {
            Self::Network(s) => s.shutdown(how),
            Self::Local(s) => s.shutdown(how),
        }
    }
    pub fn set_read_timeout(&self, t: Option<Duration>) -> io::Result<()> {
        match self {
            Self::Network(s) => s.set_read_timeout(t),
            Self::Local(s) => s.set_read_timeout(t),
        }
    }
    pub fn set_write_timeout(&self, t: Option<Duration>) -> io::Result<()> {
        match self {
            Self::Network(s) => s.set_write_timeout(t),
            Self::Local(s) => s.set_write_timeout(t),
        }
    }
}
impl From<secure::Channel> for Connection {
    fn from(link: secure::Channel) -> Self {
        Self {
            read: Box::new(link.read),
            write: Box::new(link.write),
            close: Stop::Network(link.close),
        }
    }
}
impl Connection {
    pub(crate) fn same_mac(socket: UnixStream) -> io::Result<Self> {
        socket.set_read_timeout(Some(Duration::from_secs(38)))?;
        socket.set_write_timeout(Some(Duration::from_secs(5)))?;
        Ok(Self {
            read: Box::new(socket.try_clone()?),
            write: Box::new(socket.try_clone()?),
            close: Stop::Local(socket),
        })
    }
}
