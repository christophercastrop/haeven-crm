-- Migración 3: buzón que recibe los correos de Treatwell. La contraseña NO está aquí, sino en el
-- Administrador de credenciales, para que no viaje en las copias.

CREATE TABLE mailbox (
  id             INTEGER PRIMARY KEY CHECK (id = 1),
  address        TEXT NOT NULL,
  connected_at   TEXT NOT NULL,
  uid_validity   INTEGER NOT NULL DEFAULT 0,
  last_uid       INTEGER NOT NULL DEFAULT 0,
  last_ok_at     TEXT,
  -- Desde cuándo falla sin parar. NULL = la última lectura fue bien.
  failing_since  TEXT,
  error          TEXT
);

-- Correos ya vistos, para no tratarlos dos veces. Sin contenido: solo huella, fecha y quién lo firma.
CREATE TABLE mail_messages (
  key          TEXT PRIMARY KEY,
  received_at  TEXT NOT NULL,
  trusted      INTEGER NOT NULL,
  signer       TEXT NOT NULL
);
CREATE INDEX mail_messages_received ON mail_messages (received_at);
