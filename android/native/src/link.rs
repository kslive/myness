//! Synchronous JNI methods called only by the viewer's IO workers. The handle
//! registry makes concurrent cancellation safe, even during a blocking read.
use super::{
    invalid,
    peers::{valid_key, Identity},
    secure, wire,
};
use jni::{
    objects::{JByteArray, JObject, JString, JValue},
    sys::{jbyteArray, jint, jlong, jobject, jstring},
    JNIEnv,
};
use std::{
    collections::HashMap,
    io,
    net::{Ipv4Addr, Shutdown, SocketAddr, TcpStream},
    sync::{
        atomic::{AtomicBool, AtomicI64, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::Duration,
};
use zeroize::Zeroizing;

#[derive(Default)]
struct Link {
    cancelled: AtomicBool,
    socket: Mutex<Option<TcpStream>>,
    incoming: Mutex<Option<secure::Reader>>,
    outgoing: Mutex<Option<secure::Writer>>,
}
type Registry = Mutex<HashMap<i64, Arc<Link>>>;
fn registry() -> &'static Registry {
    static ALL: OnceLock<Registry> = OnceLock::new();
    ALL.get_or_init(Registry::default)
}
fn get(handle: i64) -> io::Result<Arc<Link>> {
    registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&handle)
        .cloned()
        .ok_or_else(closed)
}
fn closed() -> io::Error {
    io::ErrorKind::Interrupted.into()
}
fn jerr(_: jni::errors::Error) -> io::Error {
    invalid("Ошибка соединения с Android")
}
fn failure(env: &mut JNIEnv, err: io::Error) {
    if env.exception_check().unwrap_or(true) {
        return;
    }
    let text = match err.kind() {
        io::ErrorKind::InvalidData => err.to_string(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => {
            "Мак не отвечает. Проверь сеть и Bridge.".into()
        }
        io::ErrorKind::ConnectionRefused => {
            "Bridge недоступен. Проверь, включён ли доступ на Маке.".into()
        }
        io::ErrorKind::PermissionDenied => "Разреши доступ к локальной сети.".into(),
        _ => "Связь с Маком прервалась.".into(),
    };
    let _ = env.throw_new("java/io/IOException", text);
}

fn unpack_key(raw: &[u8]) -> io::Result<Identity> {
    if raw.len() != 96 {
        return Err(invalid("Неверный ключ устройства"));
    }
    let public =
        std::str::from_utf8(&raw[32..]).map_err(|_| invalid("Неверный ключ устройства"))?;
    if !valid_key(public) {
        return Err(invalid("Неверный ключ устройства"));
    }
    let mut private = Zeroizing::new([0u8; 32]);
    private.copy_from_slice(&raw[..32]);
    Ok(Identity {
        private,
        public: public.into(),
    })
}

#[no_mangle]
pub extern "system" fn Java_io_kslive_myness_NativeLink_generate(
    mut env: JNIEnv,
    _: JObject,
) -> jbyteArray {
    let result = (|| {
        let id = Identity::generate()?;
        let mut bytes = Zeroizing::new(Vec::with_capacity(96));
        bytes.extend_from_slice(id.private.as_ref());
        bytes.extend_from_slice(id.public.as_bytes());
        Ok(env.byte_array_from_slice(&bytes).map_err(jerr)?.into_raw())
    })();
    result.unwrap_or_else(|e| {
        failure(&mut env, e);
        std::ptr::null_mut()
    })
}
#[no_mangle]
pub extern "system" fn Java_io_kslive_myness_NativeLink_create(_: JNIEnv, _: JObject) -> jlong {
    static NEXT: AtomicI64 = AtomicI64::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(id, Arc::new(Link::default()));
    id
}
#[no_mangle]
pub extern "system" fn Java_io_kslive_myness_NativeLink_connect(
    mut env: JNIEnv,
    this: JObject,
    handle: jlong,
    raw: JByteArray,
    ip: JString,
    port: jint,
    service: JString,
    expected: JString,
) -> jstring {
    let result = (|| -> io::Result<jstring> {
        let link = get(handle)?;
        let identity = unpack_key(&Zeroizing::new(env.convert_byte_array(&raw).map_err(jerr)?))?;
        let address: String = env.get_string(&ip).map_err(jerr)?.into();
        let host: Ipv4Addr = address
            .parse()
            .map_err(|_| invalid("Нужна локальная сеть IPv4"))?;
        let pin: String = env.get_string(&service).map_err(jerr)?.into();
        let key: String = env.get_string(&expected).map_err(jerr)?.into();
        if !(1..=65535).contains(&port)
            || pin.len() != 20
            || !pin.bytes().all(|c| c.is_ascii_hexdigit())
            || (!key.is_empty() && !valid_key(&key))
        {
            return Err(invalid("Неверный адрес Bridge"));
        }
        let socket = TcpStream::connect_timeout(
            &SocketAddr::new(host.into(), port as u16),
            Duration::from_secs(4),
        )?;
        *link.socket.lock().map_err(|_| closed())? = Some(socket.try_clone()?);
        if link.cancelled.load(Ordering::Acquire) {
            return Err(closed());
        }
        let ch = secure::client(socket, &identity, &key, &pin, |code| {
            if link.cancelled.load(Ordering::Acquire) {
                return false;
            }
            let Ok(value) = env.new_string(code) else {
                return false;
            };
            env.call_method(
                &this,
                "confirm",
                "(Ljava/lang/String;)Z",
                &[JValue::Object(&value)],
            )
            .and_then(|v| v.z())
            .unwrap_or(false)
        })?;
        if link.cancelled.load(Ordering::Acquire) {
            return Err(closed());
        }
        *link.incoming.lock().map_err(|_| closed())? = Some(ch.read);
        *link.outgoing.lock().map_err(|_| closed())? = Some(ch.write);
        Ok(env.new_string(ch.key).map_err(jerr)?.into_raw())
    })();
    result.unwrap_or_else(|e| {
        failure(&mut env, e);
        std::ptr::null_mut()
    })
}

#[no_mangle]
pub extern "system" fn Java_io_kslive_myness_NativeLink_read(
    mut env: JNIEnv,
    _: JObject,
    handle: jlong,
) -> jobject {
    let result = (|| -> io::Result<jobject> {
        let link = get(handle)?;
        let mut guard = link.incoming.lock().map_err(|_| closed())?;
        let wire::Packet(kind, bytes) = wire::Packet::read(guard.as_mut().ok_or_else(closed)?)?;
        let data = env.byte_array_from_slice(&bytes).map_err(jerr)?;
        Ok(env
            .new_object(
                "io/kslive/myness/Packet",
                "(I[B)V",
                &[JValue::Int(kind.into()), JValue::Object(&data)],
            )
            .map_err(jerr)?
            .into_raw())
    })();
    result.unwrap_or_else(|e| {
        failure(&mut env, e);
        std::ptr::null_mut()
    })
}

#[no_mangle]
pub extern "system" fn Java_io_kslive_myness_NativeLink_write(
    mut env: JNIEnv,
    _: JObject,
    handle: jlong,
    kind: jint,
    data: JByteArray,
) {
    let result = (|| -> io::Result<()> {
        let link = get(handle)?;
        let n = env.get_array_length(&data).map_err(jerr)?;
        if !matches!(kind, 0 | 4)
            || n < 1
            || (kind == 4 && n as usize > wire::BLOCK)
            || n > 12 * 1024 * 1024
        {
            return Err(invalid("Неверный размер команды"));
        }
        let mut guard = link.outgoing.lock().map_err(|_| closed())?;
        let bytes = env.convert_byte_array(&data).map_err(jerr)?;
        wire::Packet(kind as u8, bytes).write(guard.as_mut().ok_or_else(closed)?)
    })();
    if let Err(e) = result {
        failure(&mut env, e)
    }
}

#[no_mangle]
pub extern "system" fn Java_io_kslive_myness_NativeLink_close(
    _: JNIEnv,
    _: JObject,
    handle: jlong,
) {
    let link = registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&handle);
    if let Some(link) = link {
        link.cancelled.store(true, Ordering::Release);
        if let Ok(guard) = link.socket.lock() {
            if let Some(socket) = guard.as_ref() {
                let _ = socket.shutdown(Shutdown::Both);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn malformed_local_keys_are_rejected() {
        assert!(unpack_key(&[0; 31]).is_err());
        assert!(unpack_key(&[0; 96]).is_err());
        let id = Identity::generate().unwrap();
        let mut bytes = Zeroizing::new(id.private.to_vec());
        bytes.extend_from_slice(id.public.as_bytes());
        assert_eq!(unpack_key(&bytes).unwrap().public, id.public);
    }
}
