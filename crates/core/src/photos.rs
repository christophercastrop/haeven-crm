use std::collections::HashSet;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::{Duration as StdDuration, SystemTime};

use chrono::Duration;
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageDecoder, ImageReader, Limits};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use crate::clients::ClientRow;
use crate::db::{audit, parse_iso};
use crate::{Actor, Error, Result, Store};

pub const MAX_UPLOAD_BYTES: usize = 20 * 1024 * 1024;
const NO_PHOTO: Error = Error::NotFound("No se encuentra esa foto.");

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhotoRow {
    pub id: i64,
    pub visit_id: Option<i64>,
    pub created_at: String,
}

/// Foto lista para guardar: orientada, reducida y vuelta a codificar.
pub struct ProcessedPhoto {
    full: Vec<u8>,
    thumb: Vec<u8>,
}

/// Decodifica y reescribe la imagen desde los píxeles, así que GPS, modelo de móvil y demás metadatos
/// no pueden sobrevivir. Costoso: llamar sin tener bloqueado el `Store`.
pub fn process_photo(bytes: &[u8]) -> Result<ProcessedPhoto> {
    let bad = |_| Error::invalid("Ese archivo no es una foto válida. Usa JPG, PNG o WebP.");
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    // Una imagen pequeña en disco puede descomprimirse en varios GB.
    let mut limits = Limits::default();
    limits.max_image_width = Some(12_000);
    limits.max_image_height = Some(12_000);
    limits.max_alloc = Some(300 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(bad)?;
    let orientation = decoder.orientation().map_err(bad)?;
    let mut img = DynamicImage::from_decoder(decoder).map_err(bad)?;
    img.apply_orientation(orientation);
    let shrink = |img: &DynamicImage, max: u32| {
        if img.width() > max || img.height() > max {
            img.resize(max, max, image::imageops::FilterType::CatmullRom)
        } else {
            img.clone()
        }
    };
    let encode = |img: &DynamicImage, quality: u8| -> Result<Vec<u8>> {
        let mut out = Vec::new();
        img.to_rgb8()
            .write_with_encoder(JpegEncoder::new_with_quality(&mut out, quality))
            .map_err(Error::internal)?;
        Ok(out)
    };
    let full = shrink(&img, 1600);
    Ok(ProcessedPhoto {
        thumb: encode(&shrink(&full, 480), 75)?,
        full: encode(&full, 82)?,
    })
}

/// El nombre viene de la base de datos, pero se valida igualmente: nunca debe salir de la carpeta.
fn photo_path(data_dir: &Path, name: &str, thumb: bool) -> Result<PathBuf> {
    if name.len() != 32 || !name.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Error::internal("nombre de foto inesperado"));
    }
    Ok(data_dir.join("photos").join(if thumb {
        format!("{name}_t.jpg")
    } else {
        format!("{name}.jpg")
    }))
}

/// Borra archivos ya desvinculados. Un fallo no se propaga: el barrido del arranque los recoge.
pub(crate) fn remove_files(data_dir: &Path, names: &[String]) {
    for name in names {
        for thumb in [false, true] {
            if let Ok(p) = photo_path(data_dir, name, thumb) {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

impl Store {
    pub(crate) fn photos_of(&self, client_id: i64) -> Result<Vec<PhotoRow>> {
        let mut st = self.conn.prepare("SELECT id, visit_id, created_at FROM photos WHERE client_id = ? ORDER BY created_at DESC, id DESC")?;
        let rows = st.query_map([client_id], |r| {
            Ok(PhotoRow {
                id: r.get(0)?,
                visit_id: r.get(1)?,
                created_at: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Comprobación previa, antes de gastar CPU en procesar la imagen. `add_photo` la repite.
    pub fn check_photo_upload(&self, actor: &Actor, client_id: i64) -> Result<()> {
        self.photo_client(actor, client_id).map(|_| ())
    }

    fn photo_client(&self, actor: &Actor, client_id: i64) -> Result<ClientRow> {
        let c = self.accessible(actor, client_id)?;
        if !c.consents.photos {
            return Err(Error::Consent(
                "El cliente no ha dado permiso para guardar fotos.",
            ));
        }
        Ok(c)
    }

    pub fn add_photo(
        &mut self,
        actor: &Actor,
        client_id: i64,
        visit_id: Option<i64>,
        photo: &ProcessedPhoto,
    ) -> Result<i64> {
        self.photo_client(actor, client_id)?;
        if let Some(v) = visit_id {
            let ok: bool = self.conn.query_row(
                "SELECT EXISTS (SELECT 1 FROM visits WHERE id = ? AND client_id = ?)",
                [v, client_id],
                |r| r.get(0),
            )?;
            if !ok {
                return Err(Error::invalid("Esa visita es de otro cliente."));
            }
        }
        let name = hex::encode(rand::random::<[u8; 16]>());
        let saved = (|| -> Result<i64> {
            std::fs::write(photo_path(&self.data_dir, &name, false)?, &photo.full)?;
            std::fs::write(photo_path(&self.data_dir, &name, true)?, &photo.thumb)?;
            let now = self.now_iso();
            let tx = self.conn.transaction()?;
            tx.execute(
                "INSERT INTO photos (client_id, visit_id, file_name, created_by, created_at) VALUES (?,?,?,?,?)",
                params![client_id, visit_id, name, actor.id, now],
            )?;
            let id = tx.last_insert_rowid();
            audit(&tx, &now, Some(actor.id), "photo_create", "photo", Some(id))?;
            tx.commit()?;
            Ok(id)
        })();
        if saved.is_err() {
            remove_files(&self.data_dir, &[name]);
        }
        saved
    }

    pub fn read_photo(&self, actor: &Actor, id: i64, thumb: bool) -> Result<Vec<u8>> {
        let (client, name): (i64, String) = self
            .conn
            .query_row(
                "SELECT client_id, file_name FROM photos WHERE id = ?",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or(NO_PHOTO)?;
        self.accessible(actor, client).map_err(|_| NO_PHOTO)?;
        std::fs::read(photo_path(&self.data_dir, &name, thumb)?).map_err(|_| NO_PHOTO)
    }

    pub fn delete_photo(&mut self, actor: &Actor, id: i64) -> Result<()> {
        let (client, name, by, at): (i64, String, Option<i64>, String) = self
            .conn
            .query_row(
                "SELECT client_id, file_name, created_by, created_at FROM photos WHERE id = ?",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?
            .ok_or(NO_PHOTO)?;
        self.accessible(actor, client).map_err(|_| NO_PHOTO)?;
        let own_recent = by == Some(actor.id) && self.now() - parse_iso(&at)? < Duration::hours(24);
        if !actor.is_owner() && !own_recent {
            return Err(Error::Forbidden(
                "Solo puedes borrar las fotos que has hecho hoy.".into(),
            ));
        }
        let now = self.now_iso();
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM photos WHERE id = ?", [id])?;
        audit(&tx, &now, Some(actor.id), "photo_delete", "photo", Some(id))?;
        tx.commit()?;
        remove_files(&self.data_dir, &[name]);
        Ok(())
    }

    /// Al arrancar: borra fotos sin fila (corte de luz entre confirmar y borrar) y las copias previas a una
    /// actualización con más de 30 días, para que un cliente suprimido no permanezca en disco.
    pub(crate) fn sweep_orphan_photos(&self) -> Result<()> {
        let mut st = self.conn.prepare("SELECT file_name FROM photos")?;
        let known: HashSet<String> = st
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for e in std::fs::read_dir(self.data_dir.join("photos"))? {
            let e = e?;
            let file = e.file_name().to_string_lossy().into_owned();
            let Some(stem) = file.strip_suffix(".jpg") else {
                continue;
            };
            if !known.contains(stem.strip_suffix("_t").unwrap_or(stem)) {
                let _ = std::fs::remove_file(e.path());
            }
        }
        for e in std::fs::read_dir(&self.data_dir)? {
            let e = e?;
            let old = e
                .metadata()?
                .modified()
                .ok()
                .and_then(|m| SystemTime::now().duration_since(m).ok())
                .is_some_and(|d| d > StdDuration::from_secs(30 * 86_400));
            if old
                && e.file_name()
                    .to_string_lossy()
                    .starts_with("antes-de-actualizar-")
            {
                let _ = std::fs::remove_file(e.path());
            }
            // Restos sin cifrar de una copia interrumpida por un apagón.
            let name = e.file_name().to_string_lossy().into_owned();
            if ["copia-", "prueba-", "recuperar-"]
                .iter()
                .any(|p| name.starts_with(p))
            {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
        Ok(())
    }
}
