//! Copias cifradas.
//!
//! Formato `.hvbk`: MAGIC(5) | sal(16) | prefijo de nonce(7) | bloques.
//! Cada bloque es AES-256-GCM de hasta 1 MiB con nonce = prefijo | contador(4, BE) | último(1), la
//! construcción STREAM: detecta bloques cambiados, reordenados o que falten al final.
//! Clave = Argon2id(frase, sal). Sin la frase no se puede recuperar.

use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use argon2::Argon2;
use chrono::{DateTime, NaiveDateTime, Utc};
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;

use crate::{Actor, Error, Result, Store};

const MAGIC: &[u8; 5] = b"HVBK2";
const CHUNK: usize = 1024 * 1024;
const TAG: usize = 16;
const KEEP: usize = 30;

const BAD_BACKUP: &str = "La frase no es correcta o la copia está dañada.";

/// Frase legible para apuntar en papel: 6 grupos de 4, sin caracteres que se confundan (120 bits aprox.).
pub fn generate_passphrase() -> String {
    const ABC: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
    (0..6)
        .map(|_| {
            (0..4)
                .map(|_| ABC[rand::random_range(0..ABC.len())] as char)
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("-")
}

fn cipher(passphrase: &str, salt: &[u8]) -> Result<Aes256Gcm> {
    let mut key = [0u8; 32];
    // Se normaliza lo que se teclea a mano desde el papel.
    let phrase = passphrase.trim().to_lowercase();
    Argon2::default()
        .hash_password_into(phrase.as_bytes(), salt, &mut key)
        .map_err(Error::internal)?;
    Aes256Gcm::new_from_slice(&key).map_err(Error::internal)
}

fn nonce(prefix: &[u8; 7], counter: u32, last: bool) -> [u8; 12] {
    let mut n = [0u8; 12];
    n[..7].copy_from_slice(prefix);
    n[7..11].copy_from_slice(&counter.to_be_bytes());
    n[11] = last as u8;
    n
}

struct Encryptor<W: Write> {
    out: W,
    cipher: Aes256Gcm,
    prefix: [u8; 7],
    counter: u32,
    buf: Vec<u8>,
}

impl<W: Write> Encryptor<W> {
    fn flush_chunk(&mut self, last: bool) -> io::Result<()> {
        let n = nonce(&self.prefix, self.counter, last);
        let ct = self
            .cipher
            .encrypt(&Nonce::from(n), self.buf.as_slice())
            .map_err(|_| io::Error::other("cifrado"))?;
        self.out.write_all(&ct)?;
        self.counter = self
            .counter
            .checked_add(1)
            .ok_or_else(|| io::Error::other("copia demasiado grande"))?;
        self.buf.clear();
        Ok(())
    }
    fn finish(mut self) -> io::Result<W> {
        self.flush_chunk(true)?;
        Ok(self.out)
    }
}

impl<W: Write> Write for Encryptor<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        // El bloque lleno se escribe solo cuando llega más: así el último siempre va marcado como tal.
        if self.buf.len() == CHUNK {
            self.flush_chunk(false)?;
        }
        let n = data.len().min(CHUNK - self.buf.len());
        self.buf.extend_from_slice(&data[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn decrypt(input: &Path, passphrase: &str, out: &mut impl Write) -> Result<()> {
    let bad = || Error::invalid(BAD_BACKUP);
    let mut r = BufReader::new(File::open(input)?);
    let mut head = [0u8; 28];
    r.read_exact(&mut head).map_err(|_| bad())?;
    if &head[..5] != MAGIC {
        return Err(Error::invalid("Ese archivo no es una copia de esta app."));
    }
    let prefix: [u8; 7] = head[21..28].try_into().expect("7 bytes");
    let cipher = cipher(passphrase, &head[5..21])?;
    let read_chunk = |r: &mut BufReader<File>| -> Result<Vec<u8>> {
        let mut v = Vec::with_capacity(CHUNK + TAG);
        r.take((CHUNK + TAG) as u64).read_to_end(&mut v)?;
        Ok(v)
    };
    let mut current = read_chunk(&mut r)?;
    let mut counter = 0u32;
    loop {
        let next = read_chunk(&mut r)?;
        let last = next.is_empty();
        let plain = cipher
            .decrypt(
                &Nonce::from(nonce(&prefix, counter, last)),
                current.as_slice(),
            )
            .map_err(|_| bad())?;
        out.write_all(&plain)?;
        if last {
            return Ok(());
        }
        counter = counter.checked_add(1).ok_or_else(bad)?;
        current = next;
    }
}

/// Instantánea en disco de lo que va a entrar en la copia. Se crea con el `Store` bloqueado (rápido) y se
/// comprime y cifra después sin bloquearlo. Se borra sola.
pub struct Snapshot {
    dir: tempfile::TempDir,
    stamp: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreReport {
    pub clients: i64,
    pub visits: i64,
    pub photos: i64,
    pub missing_photos: i64,
}

impl Store {
    pub fn snapshot(&self) -> Result<Snapshot> {
        // Dentro de la carpeta de datos: contiene datos sin cifrar y no debe pasar por el temporal del sistema.
        let dir = tempfile::Builder::new()
            .prefix("copia-")
            .tempdir_in(&self.data_dir)?;
        self.conn.execute(
            "VACUUM INTO ?",
            [dir.path().join("haeven.db").to_string_lossy()],
        )?;
        let photos = dir.path().join("photos");
        std::fs::create_dir(&photos)?;
        for e in std::fs::read_dir(self.data_dir.join("photos"))? {
            let e = e?;
            let to = photos.join(e.file_name());
            if std::fs::hard_link(e.path(), &to).is_err() {
                std::fs::copy(e.path(), &to)?;
            }
        }
        Ok(Snapshot {
            dir,
            stamp: self.now().format("%Y%m%d-%H%M%S").to_string(),
        })
    }

    pub fn require_owner(&self, actor: &Actor) -> Result<()> {
        actor.require_owner()
    }
}

impl Snapshot {
    pub fn write(self, backup_dir: &Path, passphrase: &str) -> Result<PathBuf> {
        std::fs::create_dir_all(backup_dir)?;
        let target = backup_dir.join(format!("haeven-{}.hvbk", self.stamp));
        let partial = target.with_extension("parcial");
        let result = (|| -> Result<()> {
            let salt: [u8; 16] = rand::random();
            let prefix: [u8; 7] = rand::random();
            let mut out = BufWriter::new(File::create(&partial)?);
            out.write_all(MAGIC)?;
            out.write_all(&salt)?;
            out.write_all(&prefix)?;
            let enc = Encryptor {
                out,
                cipher: cipher(passphrase, &salt)?,
                prefix,
                counter: 0,
                buf: Vec::with_capacity(CHUNK),
            };
            let mut tar = tar::Builder::new(GzEncoder::new(enc, Compression::fast()));
            tar.append_dir_all(".", self.dir.path())?;
            let out = tar.into_inner()?.finish()?.finish()?;
            out.into_inner()
                .map_err(|e| Error::internal(e.error()))?
                .sync_all()?;
            // Una copia que no se puede leer no es una copia: se verifica antes de darle nombre definitivo.
            decrypt(&partial, passphrase, &mut io::sink())?;
            std::fs::rename(&partial, &target)?;
            Ok(())
        })();
        if let Err(e) = result {
            let _ = std::fs::remove_file(&partial);
            return Err(e);
        }
        let all = list_backups(backup_dir)?;
        for old in all.iter().take(all.len().saturating_sub(KEEP)) {
            let _ = std::fs::remove_file(old);
        }
        Ok(target)
    }
}

/// Copias de la carpeta, de más antigua a más reciente.
pub fn list_backups(dir: &Path) -> Result<Vec<PathBuf>> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| backup_time(p).is_some())
        .collect();
    v.sort();
    Ok(v)
}

/// Fecha según el nombre del archivo: la del disco cambia al sincronizar con la nube.
pub fn backup_time(p: &Path) -> Option<DateTime<Utc>> {
    let stamp = p
        .file_name()?
        .to_str()?
        .strip_prefix("haeven-")?
        .strip_suffix(".hvbk")?;
    Some(
        NaiveDateTime::parse_from_str(stamp, "%Y%m%d-%H%M%S")
            .ok()?
            .and_utc(),
    )
}

/// Restaura en una carpeta vacía o inexistente. No toca nada hasta verificar la copia entera.
pub fn restore(file: &Path, passphrase: &str, target: &Path) -> Result<RestoreReport> {
    if target.exists() && std::fs::read_dir(target)?.next().is_some() {
        return Err(Error::Conflict(
            "La carpeta de destino no está vacía.".into(),
        ));
    }
    std::fs::create_dir_all(target)?;
    let mut tmp = tempfile::tempfile_in(target)?;
    decrypt(file, passphrase, &mut tmp)?;
    io::Seek::rewind(&mut tmp)?;
    tar::Archive::new(GzDecoder::new(BufReader::new(tmp))).unpack(target)?;

    let db =
        Connection::open_with_flags(target.join("haeven.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let ok: String = db.pragma_query_value(None, "integrity_check", |r| r.get(0))?;
    if ok != "ok" {
        return Err(Error::Internal(format!(
            "la base de datos restaurada tiene errores: {ok}"
        )));
    }
    let count = |t: &str| {
        db.query_row(&format!("SELECT count(*) FROM {t}"), [], |r| {
            r.get::<_, i64>(0)
        })
    };
    let mut st = db.prepare("SELECT file_name FROM photos")?;
    let mut missing = 0;
    for n in st.query_map([], |r| r.get::<_, String>(0))? {
        missing += !target.join("photos").join(format!("{}.jpg", n?)).exists() as i64;
    }
    Ok(RestoreReport {
        clients: count("clients")?,
        visits: count("visits")?,
        photos: count("photos")?,
        missing_photos: missing,
    })
}

impl Store {
    /// Recupera una copia en una app sin configurar (PC nuevo). Todo se prepara y comprueba aparte; los datos
    /// actuales se sustituyen al final en una sola transacción. `save_phrase` guarda la frase, ya comprobada.
    pub fn recover(
        &mut self,
        file: &Path,
        passphrase: &str,
        save_phrase: impl FnOnce() -> Result<()>,
    ) -> Result<RestoreReport> {
        if !self.needs_setup()? {
            return Err(Error::Conflict(
                "La app ya está configurada. Una copia solo se recupera en una app nueva.".into(),
            ));
        }
        let dir = tempfile::Builder::new()
            .prefix("recuperar-")
            .tempdir_in(&self.data_dir)?;
        let target = dir.path().join("datos");
        let report = restore(file, passphrase, &target)?;
        // Abrirla la pone al día si es de una versión anterior, y falla si es de una más nueva.
        let old = Store::open_with_clock(&target, self.clock.clone())?;
        if old.needs_setup()? {
            return Err(Error::invalid("Esa copia está vacía."));
        }
        // Lo que dependía del PC anterior: sesiones abiertas, correo (su contraseña no va en la copia), red y
        // carpeta de copias.
        old.conn.execute("DELETE FROM sessions", [])?;
        old.conn.execute("DELETE FROM mailbox", [])?;
        old.conn
            .execute("DELETE FROM settings WHERE key = 'lan'", [])?;
        if old
            .setting("backup_dir")?
            .is_some_and(|d| !Path::new(&d).is_dir())
        {
            old.conn
                .execute("DELETE FROM settings WHERE key = 'backup_dir'", [])?;
        }
        // Las fotos primero: si algo falla después, sobran archivos que se limpian al arrancar, pero no falta ninguno.
        for e in std::fs::read_dir(target.join("photos"))? {
            let e = e?;
            std::fs::rename(e.path(), self.data_dir.join("photos").join(e.file_name()))?;
        }
        save_phrase()?;
        rusqlite::backup::Backup::new(&old.conn, &mut self.conn)?.run_to_completion(
            1000,
            std::time::Duration::ZERO,
            None,
        )?;
        let now = self.now_iso();
        crate::db::audit(&self.conn, &now, None, "recover", "backup", None)?;
        Ok(report)
    }
}

/// Restaura en una carpeta temporal que se borra al terminar, solo para comprobar que la copia sirve.
pub fn check_backup(file: &Path, passphrase: &str, scratch: &Path) -> Result<RestoreReport> {
    let dir = tempfile::Builder::new()
        .prefix("prueba-")
        .tempdir_in(scratch)?;
    restore(file, passphrase, &dir.path().join("datos"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// El corte también rompería la descompresión, pero el cifrado debe detectarlo por sí solo.
    #[test]
    fn el_cifrado_detecta_que_falta_el_final() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("x");
        let (salt, prefix) = ([1u8; 16], [2u8; 7]);
        let mut out = MAGIC.to_vec();
        out.extend(salt);
        out.extend(prefix);
        let mut enc = Encryptor {
            out,
            cipher: cipher("f", &salt).unwrap(),
            prefix,
            counter: 0,
            buf: Vec::new(),
        };
        enc.write_all(&vec![7; 2 * CHUNK]).unwrap();
        let full = enc.finish().unwrap();
        std::fs::write(&file, &full).unwrap();
        let mut plain = Vec::new();
        decrypt(&file, "f", &mut plain).unwrap();
        assert_eq!(plain, vec![7; 2 * CHUNK]);
        std::fs::write(&file, &full[..28 + CHUNK + TAG]).unwrap();
        assert!(decrypt(&file, "f", &mut io::sink()).is_err());
    }
}
