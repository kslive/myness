//! Explicit single-file transfers. A sender supplies a leaf name, never a destination.
//! Receive to a private, unlinked-on-error staging file. Publish with no overwrite.
use crate::{apple::location, invalid, peers::*, wire::*};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};
pub const LIMIT: u64 = 4 * 1024 * 1024 * 1024;
pub fn inbox() -> PathBuf {
    location().join("Myness Files")
}
fn safe(name: &str) -> bool {
    name.len() <= 214
        && !name.trim().is_empty()
        && !name.starts_with('.')
        && name.trim() == name
        && !name.contains(['/', ':', '\\'])
        && !name
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
}
pub struct Source {
    pub name: String,
    pub size: u64,
    file: File,
}
impl Source {
    pub fn open(path: &Path) -> io::Result<Self> {
        let name = path
            .file_name()
            .and_then(|f| f.to_str())
            .filter(|s| safe(s))
            .ok_or_else(|| invalid("Выбери обычный файл"))?;
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)?;
        let meta = file.metadata()?;
        if !meta.is_file() || meta.len() > LIMIT {
            return Err(invalid("Можно передать файл до 4 ГБ"));
        }
        Ok(Self {
            name: name.to_string(),
            size: meta.len(),
            file,
        })
    }
    pub fn send_to(&mut self, out: &Out) -> io::Result<()> {
        let mut count = 0;
        while count < self.size {
            let mut data = vec![0; (self.size - count).min(BLOCK as u64) as usize];
            self.file.read_exact(&mut data)?;
            count += data.len() as u64;
            out.push(Packet(FILE, data))?;
        }
        Ok(())
    }
    pub fn send(mut self, w: &mut impl Write, mut progress: impl FnMut(u64)) -> io::Result<()> {
        let mut count = 0;
        let mut buf = vec![0; BLOCK];
        while count < self.size {
            let n = (self.size - count).min(BLOCK as u64) as usize;
            self.file.read_exact(&mut buf[..n])?;
            Packet(FILE, buf[..n].to_vec()).write(w)?;
            count += n as u64;
            progress(count);
        }
        Ok(())
    }
}
pub struct Receive {
    part: PathBuf,
    dest: PathBuf,
    file: File,
    size: u64,
    pub count: u64,
}
impl Receive {
    pub fn new(name: &str, size: u64) -> io::Result<Self> {
        Self::under(&inbox(), name, size)
    }
    fn under(dir: &Path, name: &str, size: u64) -> io::Result<Self> {
        if !safe(name) || size > LIMIT {
            return Err(invalid("Проверь имя и размер файла"));
        }
        let mut parent = dir.to_owned();
        if dir.exists() {
            let meta = fs::symlink_metadata(dir)?;
            if !meta.is_dir() {
                return Err(invalid("Не удалось открыть папку для передачи"));
            }
        } else {
            secure_dir(dir)?
        }
        // Never change permissions of a user's pre-existing folder.
        if fs::symlink_metadata(dir)?.permissions().readonly() {
            return Err(invalid("Папка только для чтения"));
        }
        let part = dir.join(format!(".myness-{}.part", hex(&random::<16>()?)));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&part)?;
        parent.push(name);
        Ok(Self {
            part,
            dest: parent,
            file,
            size,
            count: 0,
        })
    }
    pub fn chunk(&mut self, bytes: &[u8]) -> io::Result<()> {
        if bytes.is_empty() || bytes.len() > BLOCK || self.count + bytes.len() as u64 > self.size {
            return Err(invalid("Неверная длина файла"));
        }
        self.file.write_all(bytes)?;
        self.count += bytes.len() as u64;
        Ok(())
    }
    pub fn finish(self) -> io::Result<PathBuf> {
        if self.size != self.count {
            return Err(invalid("Передан неполный файл"));
        }
        self.file.sync_all()?;
        let stem = self.dest.file_stem().unwrap().to_string_lossy();
        let ext = self
            .dest
            .extension()
            .map(|x| format!(".{}", x.to_string_lossy()))
            .unwrap_or_default();
        for n in 1..10000 {
            let path = if n == 1 {
                self.dest.clone()
            } else {
                self.dest.with_file_name(format!("{stem} {n}{ext}"))
            };
            match fs::hard_link(&self.part, &path) {
                Ok(_) => return Ok(path),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(invalid("В папке слишком много файлов с таким именем"))
    }
}
impl Drop for Receive {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.part);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn safe_transfer() {
        let d = std::env::temp_dir().join(hex(&random::<16>().unwrap()));
        for name in [
            "/etc/passwd",
            "..",
            "../a",
            "x/../../a",
            ".zprofile",
            "x\\y",
            "a:b",
            "a\nb",
            "  ",
        ] {
            assert!(Receive::under(&d, name, 4).is_err())
        }
        for _ in 0..2 {
            let mut item = Receive::under(&d, "Картинка 1.png", 3).unwrap();
            item.chunk(b"abc").unwrap();
            assert_eq!(fs::read(item.finish().unwrap()).unwrap(), b"abc");
        }
        let mut broken = Receive::under(&d, "aborted", 2).unwrap();
        assert!(broken.chunk(b"abc").is_err());
        assert!(broken.finish().is_err());
        assert_eq!(fs::read_dir(&d).unwrap().count(), 2);
        fs::remove_dir_all(d).unwrap()
    }
}
