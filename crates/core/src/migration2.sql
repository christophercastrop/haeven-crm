-- Migración 2: importes incluidos en plan o bono, receta del corte y correcciones.

ALTER TABLE services ADD COLUMN kind TEXT NOT NULL DEFAULT 'other' CHECK (kind IN ('cut','beard','both','other'));

-- Lo incluido conserva su precio de tarifa, pero no suma en el total de la visita.
ALTER TABLE visit_services ADD COLUMN covered_by TEXT CHECK (covered_by IN ('subscription','voucher'));
UPDATE visit_services SET covered_by = (SELECT payment_method FROM visits v WHERE v.id = visit_id)
 WHERE visit_id IN (SELECT id FROM visits WHERE payment_method IN ('subscription','voucher'));
UPDATE visits SET total_cents = 0, payment_method = 'included' WHERE payment_method IN ('subscription','voucher');

-- JSON { clave: valor } con las claves de catalog::RECIPE.
ALTER TABLE visits ADD COLUMN recipe TEXT;
ALTER TABLE visits ADD COLUMN topic_done_at TEXT;
ALTER TABLE visits ADD COLUMN edited_by INTEGER REFERENCES users(id);
ALTER TABLE visits ADD COLUMN edited_at TEXT;

ALTER TABLE clients ADD COLUMN known_before INTEGER NOT NULL DEFAULT 0;
