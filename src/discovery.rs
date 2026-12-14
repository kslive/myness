//! Bonjour on private, directly attached Ethernet and Wi-Fi networks.
//! Addresses are hints, never identity. No scanning, SSH, port forwarding or relay.
use crate::{apple::Ptr, invalid};
use std::{
    collections::{HashMap, HashSet},
    ffi::{c_char, CStr, CString},
    io,
    net::{Ipv4Addr, SocketAddrV4, TcpListener, ToSocketAddrs},
    ptr::{null, null_mut},
    sync::mpsc::{self, Sender},
    thread,
    time::{Duration, Instant},
};
const LOCAL: &CStr = c"local.";
const SERVICE: &CStr = c"_myness._tcp";
type Text = *const c_char;
type ResultFn = unsafe extern "C" fn(Ptr, u32, u32, i32, Text, Text, Text, Ptr);
type InfoFn = unsafe extern "C" fn(Ptr, u32, u32, i32, Text, Text, u16, u16, *const u8, Ptr);
type RegFn = unsafe extern "C" fn(Ptr, u32, i32, Text, Text, Text, Ptr);
// DNSService symbols are part of libSystem on macOS.
extern "C" {
    fn DNSServiceRegister(
        d: *mut Ptr,
        f: u32,
        index: u32,
        name: Text,
        kind: Text,
        domain: Text,
        host: Text,
        port: u16,
        n: u16,
        txt: *const u8,
        cb: RegFn,
        ctx: Ptr,
    ) -> i32;
    fn DNSServiceBrowse(
        d: *mut Ptr,
        f: u32,
        index: u32,
        kind: Text,
        domain: Text,
        cb: ResultFn,
        ctx: Ptr,
    ) -> i32;
    fn DNSServiceResolve(
        d: *mut Ptr,
        f: u32,
        index: u32,
        name: Text,
        kind: Text,
        domain: Text,
        cb: InfoFn,
        ctx: Ptr,
    ) -> i32;
    fn DNSServiceRefSockFD(d: Ptr) -> i32;
    fn DNSServiceProcessResult(d: Ptr) -> i32;
    fn DNSServiceRefDeallocate(d: Ptr);
}
struct Service(Ptr);
impl Service {
    fn step(&self, ms: i32) -> io::Result<()> {
        let mut f = libc::pollfd {
            fd: unsafe { DNSServiceRefSockFD(self.0) },
            events: libc::POLLIN,
            revents: 0,
        };
        if f.fd < 0 {
            return Err(invalid("Bonjour недоступен"));
        }
        let n = unsafe { libc::poll(&mut f, 1, ms) };
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        if n > 0 && unsafe { DNSServiceProcessResult(self.0) } != 0 {
            return Err(invalid("Bonjour прерван"));
        }
        Ok(())
    }
}
impl Drop for Service {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { DNSServiceRefDeallocate(self.0) }
        }
    }
}
#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq)]
pub struct Lan {
    pub index: u32,
    pub ip: Ipv4Addr,
    pub mask: u32,
}
impl Lan {
    pub fn contains(&self, ip: Ipv4Addr) -> bool {
        (ip.is_private() || ip.is_link_local())
            && self.mask != 0
            && (u32::from(ip) & self.mask) == (u32::from(self.ip) & self.mask)
    }
}
pub fn networks() -> Vec<Lan> {
    unsafe {
        let mut first = null_mut();
        let mut result = Vec::new();
        if libc::getifaddrs(&mut first) != 0 {
            return result;
        }
        let mut item = first;
        while !item.is_null() {
            let a = &*item;
            item = a.ifa_next;
            if a.ifa_addr.is_null()
                || a.ifa_netmask.is_null()
                || a.ifa_name.is_null()
                || (*a.ifa_addr).sa_family as i32 != libc::AF_INET
                || a.ifa_flags & libc::IFF_UP as u32 == 0
                || !CStr::from_ptr(a.ifa_name).to_bytes().starts_with(b"en")
            {
                continue;
            }
            let host = |a: *mut libc::sockaddr| {
                u32::from_be((*a.cast::<libc::sockaddr_in>()).sin_addr.s_addr)
            };
            let ip = Ipv4Addr::from(host(a.ifa_addr));
            let mask = host(a.ifa_netmask);
            if (!ip.is_private() && !ip.is_link_local()) || mask.count_ones() < 8 {
                continue;
            }
            let lan = Lan {
                index: libc::if_nametoindex(a.ifa_name),
                ip,
                mask,
            };
            if lan.index != 0 {
                result.push(lan)
            }
        }
        libc::freeifaddrs(first);
        result.sort_unstable_by_key(|l| l.index);
        result
    }
}
#[derive(Clone, Debug)]
pub struct Found {
    pub id: String,
    pub kind: String,
    pub addr: SocketAddrV4,
    pub index: u32,
}
#[derive(Clone, Debug)]
pub enum Event {
    Found(Found),
    Lost(String, u32),
    NetworkUnavailable,
}
fn parse(s: &str) -> Option<(&str, &str)> {
    let (a, b) = s.split_once('-')?;
    (a.len() == 20
        && a.bytes().all(|c| c.is_ascii_hexdigit())
        && matches!(b, "book" | "imac" | "mini" | "mac" | "studio"))
    .then_some((a, b))
}
struct Records {
    active: HashSet<(String, u32)>,
    changed: Vec<(String, u32, bool)>,
}
unsafe extern "C" fn browsed(
    _: Ptr,
    f: u32,
    i: u32,
    err: i32,
    name: Text,
    _: Text,
    _: Text,
    ctx: Ptr,
) {
    if err != 0 || name.is_null() {
        return;
    }
    let name = CStr::from_ptr(name).to_string_lossy();
    if parse(&name).is_none() {
        return;
    }
    let state = &mut *ctx.cast::<Records>();
    let key = (name.to_string(), i);
    if f & 2 == 2 {
        if state.active.len() < 64 && state.active.insert(key) {
            state.changed.push((name.into_owned(), i, true));
        }
    } else if state.active.remove(&key) {
        state.changed.push((name.into_owned(), i, false))
    }
}
unsafe extern "C" fn resolved(
    _: Ptr,
    _: u32,
    _: u32,
    err: i32,
    _: Text,
    host: Text,
    port: u16,
    _: u16,
    _: *const u8,
    ctx: Ptr,
) {
    if err != 0 || host.is_null() {
        return;
    }
    let name = CStr::from_ptr(host).to_string_lossy().to_ascii_lowercase();
    let port = u16::from_be(port);
    if name.ends_with(".local.") && name.len() <= 255 && !name.contains('/') && port >= 1024 {
        *ctx.cast::<Option<(String, u16)>>() = Some((name, port));
    }
}
fn resolve(name: String, index: u32) -> Option<Found> {
    unsafe {
        let (id, kind) = parse(&name)?;
        let lan = networks().into_iter().find(|l| l.index == index)?;
        let mut result: Option<(String, u16)> = None;
        let host = CString::new(name.as_str()).ok()?;
        let mut d = null_mut();
        let rc = DNSServiceResolve(
            &mut d,
            0,
            index,
            host.as_ptr(),
            SERVICE.as_ptr(),
            LOCAL.as_ptr(),
            resolved,
            (&mut result as *mut Option<(String, u16)>).cast(),
        );
        if rc != 0 {
            return None;
        }
        let serv = Service(d);
        serv.step(2000).ok()?;
        let (target, port) = result?;
        let addr = (target.as_str(), port)
            .to_socket_addrs()
            .ok()?
            .find_map(|s| match s {
                std::net::SocketAddr::V4(v) if lan.contains(*v.ip()) => Some(v),
                _ => None,
            })?;
        Some(Found {
            id: id.into(),
            kind: kind.into(),
            addr,
            index,
        })
    }
}
fn discover(tx: &Sender<Event>) -> io::Result<()> {
    let mut db = Records {
        active: HashSet::new(),
        changed: Vec::new(),
    };
    let mut d = null_mut();
    if unsafe {
        DNSServiceBrowse(
            &mut d,
            0,
            0,
            SERVICE.as_ptr(),
            LOCAL.as_ptr(),
            browsed,
            (&mut db as *mut Records).cast(),
        )
    } != 0
    {
        return Err(invalid("Bonjour недоступен"));
    }
    let serv = Service(d);
    let mut previous = networks();
    let mut retry = Instant::now();
    let (q, rx) = mpsc::sync_channel::<(String, u32)>(72);
    let (reply, answers) = mpsc::channel();
    thread::spawn(move || {
        for (name, i) in rx {
            if let Some(v) = resolve(name.clone(), i) {
                if reply.send((name, v)).is_err() {
                    break;
                }
            }
        }
    });
    loop {
        serv.step(250)?;
        if previous != networks() {
            return Err(invalid("Сеть изменилась"));
        }
        for (name, i, added) in db.changed.drain(..) {
            if added {
                let _ = q.try_send((name, i));
            } else if let Some((id, _)) = parse(&name) {
                let _ = tx.send(Event::Lost(id.to_string(), i));
            }
        }
        while let Ok((name, info)) = answers.try_recv() {
            if db.active.contains(&(name, info.index)) && tx.send(Event::Found(info)).is_err() {
                return Ok(());
            }
        }
        if retry.elapsed() > Duration::from_secs(14) {
            retry = Instant::now();
            for tuple in &db.active {
                let _ = q.try_send(tuple.clone());
            }
            previous = networks();
        }
    }
}
pub fn browse(tx: Sender<Event>) {
    thread::spawn(move || loop {
        if discover(&tx).is_ok() || tx.send(Event::NetworkUnavailable).is_err() {
            break;
        }
        thread::sleep(Duration::from_secs(2));
    });
}
unsafe extern "C" fn registered(_: Ptr, _: u32, e: i32, _: Text, _: Text, _: Text, context: Ptr) {
    *context.cast::<i32>() = e;
}
struct Registration {
    service: Service,
    _err: Box<i32>,
    listener: TcpListener,
}
fn advertise(lan: Lan, id: &str, kind: &str) -> io::Result<Registration> {
    let listener = TcpListener::bind((lan.ip, 0))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let mut err = Box::new(0i32);
    let mut ptr = null_mut();
    let name = CString::new(format!("{id}-{kind}")).map_err(|_| invalid("Название службы"))?;
    let rc = unsafe {
        DNSServiceRegister(
            &mut ptr,
            8,
            lan.index,
            name.as_ptr(),
            SERVICE.as_ptr(),
            LOCAL.as_ptr(),
            null(),
            port.to_be(),
            0,
            null(),
            registered,
            (&mut *err as *mut i32).cast(),
        )
    };
    if rc != 0 {
        return Err(invalid("Не удалось объявить Myness"));
    }
    Ok(Registration {
        service: Service(ptr),
        _err: err,
        listener,
    })
}
/// Return false from enabled() to pause advertising and close all listeners.
pub fn serve(
    id: &str,
    kind: &str,
    enabled: impl Fn() -> bool,
    handle: impl Fn(std::net::TcpStream),
) {
    let mut active = HashMap::<Lan, Registration>::new();
    let mut then = None;
    loop {
        if then.is_none_or(|t: Instant| t.elapsed() > Duration::from_secs(2)) {
            let current = if enabled() { networks() } else { vec![] };
            active.retain(|lan, _| current.contains(lan));
            for lan in current {
                if let std::collections::hash_map::Entry::Vacant(slot) = active.entry(lan) {
                    if let Ok(reg) = advertise(lan, id, kind) {
                        slot.insert(reg);
                    }
                }
            }
            then = Some(Instant::now())
        }
        let mut fds: Vec<_> = active
            .values()
            .flat_map(|v| {
                [std::os::fd::AsRawFd::as_raw_fd(&v.listener), unsafe {
                    DNSServiceRefSockFD(v.service.0)
                }]
            })
            .map(|fd| libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            })
            .collect();
        if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, 500) } <= 0 {
            continue;
        }
        active.retain(|lan, reg| {
            if reg.service.step(0).is_err() || *reg._err != 0 {
                return false;
            }
            for _ in 0..16 {
                let Ok((conn, addr)) = reg.listener.accept() else {
                    break;
                };
                if let std::net::IpAddr::V4(v) = addr.ip() {
                    if enabled() && lan.contains(v) {
                        let _ = conn.set_nonblocking(false);
                        handle(conn)
                    }
                }
            }
            true
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_only() {
        let lan = Lan {
            index: 1,
            ip: Ipv4Addr::new(10, 0, 0, 7),
            mask: 0xffffff00,
        };
        assert!(lan.contains(Ipv4Addr::new(10, 0, 0, 8)));
        assert!(!lan.contains(Ipv4Addr::new(10, 0, 2, 7)));
        assert!(!lan.contains(Ipv4Addr::new(1, 1, 1, 1)));
    }
    #[test]
    fn typed_names() {
        assert!(parse("1234567890abcdef0001-book").is_some());
        assert!(parse("anything").is_none());
    }
}
