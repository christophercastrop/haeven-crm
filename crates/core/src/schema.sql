-- Migración 1. No editar una vez publicada: añadir una nueva en db.rs.
-- Fechas en UTC, ISO 8601 con milisegundos y 'Z' (ancho fijo: se comparan como texto).

CREATE TABLE settings (
  key    TEXT PRIMARY KEY,
  value  TEXT NOT NULL
);

CREATE TABLE users (
  id          INTEGER PRIMARY KEY,
  name        TEXT NOT NULL UNIQUE,
  role        TEXT NOT NULL CHECK (role IN ('owner','barber')),
  pin_hash    TEXT NOT NULL,
  active      INTEGER NOT NULL DEFAULT 1,
  created_at  TEXT NOT NULL
);

CREATE TABLE sessions (
  token_hash  TEXT PRIMARY KEY,
  user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  expires_at  TEXT NOT NULL
);

CREATE TABLE services (
  id            INTEGER PRIMARY KEY,
  category      TEXT NOT NULL,
  name          TEXT NOT NULL,
  duration_min  INTEGER,
  price_cents   INTEGER NOT NULL CHECK (price_cents >= 0),
  sessions      INTEGER NOT NULL DEFAULT 1 CHECK (sessions >= 1),
  active        INTEGER NOT NULL DEFAULT 1,
  UNIQUE (category, name)
);

CREATE TABLE clients (
  id                    INTEGER PRIMARY KEY,
  first_name            TEXT NOT NULL,
  last_name             TEXT,
  phone                 TEXT,
  email                 TEXT,
  notes                 TEXT,
  -- Nombre completo sin tildes ni mayúsculas, para buscar y (más adelante) emparejar.
  search_name           TEXT NOT NULL,
  consent_profile_at    TEXT,
  consent_photos_at     TEXT,
  consent_contact_at    TEXT,
  consent_text_version  TEXT,
  created_by            INTEGER REFERENCES users(id),
  created_at            TEXT NOT NULL,
  updated_at            TEXT NOT NULL
);
CREATE INDEX clients_search ON clients (search_name);

-- Un barbero anota que el cliente retira un permiso; el borrado lo ejecuta el responsable.
-- Mientras está pendiente no se pueden añadir datos nuevos de ese tipo.
CREATE TABLE consent_withdrawals (
  client_id     INTEGER NOT NULL REFERENCES clients(id) ON DELETE CASCADE,
  kind          TEXT NOT NULL CHECK (kind IN ('profile','photos','contact')),
  requested_by  INTEGER NOT NULL REFERENCES users(id),
  requested_at  TEXT NOT NULL,
  PRIMARY KEY (client_id, kind)
);

CREATE TABLE client_traits (
  id          INTEGER PRIMARY KEY,
  client_id   INTEGER NOT NULL REFERENCES clients(id) ON DELETE CASCADE,
  key         TEXT NOT NULL,
  value       TEXT NOT NULL,
  UNIQUE (client_id, key, value)
);

CREATE TABLE appointments (
  id           INTEGER PRIMARY KEY,
  -- NULL = cita importada sin confirmar a qué ficha pertenece; entonces guest_name es obligatorio.
  client_id    INTEGER REFERENCES clients(id) ON DELETE CASCADE,
  guest_name   TEXT,
  barber_id    INTEGER REFERENCES users(id),
  service_id   INTEGER REFERENCES services(id),
  starts_at    TEXT NOT NULL,
  source       TEXT NOT NULL DEFAULT 'manual' CHECK (source IN ('manual','treatwell')),
  external_id  TEXT UNIQUE,
  status       TEXT NOT NULL DEFAULT 'booked' CHECK (status IN ('booked','cancelled','done','no_show')),
  notes        TEXT,
  created_by   INTEGER REFERENCES users(id),
  created_at   TEXT NOT NULL,
  CHECK (client_id IS NOT NULL OR guest_name IS NOT NULL)
);
CREATE INDEX appointments_starts ON appointments (starts_at);
CREATE INDEX appointments_client ON appointments (client_id, starts_at);

CREATE TABLE visits (
  id              INTEGER PRIMARY KEY,
  -- Identificador que genera el móvil: reintentar un guardado no duplica la visita.
  request_id      TEXT NOT NULL UNIQUE,
  client_id       INTEGER NOT NULL REFERENCES clients(id) ON DELETE CASCADE,
  barber_id       INTEGER NOT NULL REFERENCES users(id),
  appointment_id  INTEGER UNIQUE REFERENCES appointments(id) ON DELETE SET NULL,
  visited_at      TEXT NOT NULL,
  payment_method  TEXT NOT NULL,
  total_cents     INTEGER NOT NULL CHECK (total_cents >= 0),
  cut_notes       TEXT,
  next_topic      TEXT,
  created_by      INTEGER NOT NULL REFERENCES users(id),
  created_at      TEXT NOT NULL
);
CREATE INDEX visits_client ON visits (client_id, visited_at);

CREATE TABLE visit_services (
  visit_id     INTEGER NOT NULL REFERENCES visits(id) ON DELETE CASCADE,
  service_id   INTEGER NOT NULL REFERENCES services(id),
  -- Precio aplicado ese día: cambiar la tarifa no altera el historial.
  price_cents  INTEGER NOT NULL CHECK (price_cents >= 0),
  PRIMARY KEY (visit_id, service_id)
);

CREATE TABLE photos (
  id          INTEGER PRIMARY KEY,
  client_id   INTEGER NOT NULL REFERENCES clients(id) ON DELETE CASCADE,
  visit_id    INTEGER REFERENCES visits(id) ON DELETE SET NULL,
  file_name   TEXT NOT NULL UNIQUE,
  created_by  INTEGER REFERENCES users(id),
  created_at  TEXT NOT NULL
);
CREATE INDEX photos_client ON photos (client_id, created_at);

-- Sin clave foránea a clients: el rastro sobrevive al borrado y solo guarda ids, no datos personales.
CREATE TABLE audit_log (
  id         INTEGER PRIMARY KEY,
  user_id    INTEGER,
  action     TEXT NOT NULL,
  entity     TEXT NOT NULL,
  entity_id  INTEGER,
  at         TEXT NOT NULL
);
