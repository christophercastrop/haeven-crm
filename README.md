# Haeven CRM

App de escritorio para barberías: ficha premium del cliente, resumen antes de cada cita y registro rápido de la visita, desde el PC o desde el móvil por el WiFi del local. Se apoya en Treatwell, no lo sustituye.

**Estado:** en construcción. Todavía no hay instalador.

## Este repositorio es público

No se sube nunca: correos de Treatwell, nombres, teléfonos, fotos, bases de datos, copias, claves ni PIN. Los tests usan datos inventados. `scripts/comprobar-publico.sh` lo revisa en cada subida.

## Desarrollo

Necesita Rust y Node 22.

```bash
cd web && npm ci && npm run build && cd ..
cargo run -p haeven-server
```

Se abre en `http://127.0.0.1:4600` y guarda los datos en `data/`, fuera de git. Pruebas: `cargo test --workspace` y, en `web/`, `npm run e2e`.
