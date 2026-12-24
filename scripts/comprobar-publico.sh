#!/usr/bin/env bash
# El repositorio es público: falla si se ha versionado algo que pueda contener datos reales o secretos.
# Comprueba lo que git tiene registrado, no el disco: .gitignore no protege de un `git add -f`.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

fallo=0

# 1) Tipos de archivo prohibidos. Las imágenes solo se admiten como iconos de la app.
prohibidos=$(git ls-files | grep -Ei '(^|/)(data|privado)/|\.(db|db-wal|db-shm|sqlite3?|hvbk|eml|msg|pem|pfx|p12|key)$|(^|/)\.env(\.|$)|\.(jpe?g|png|heic|webp)$' \
  | grep -Ev '^src-tauri/icons/' || true)
if [ -n "$prohibidos" ]; then
  echo "Archivos que no pueden estar en un repositorio público:"
  echo "$prohibidos"
  fallo=1
fi

# 2) Secretos con formato reconocible.
secretos=$(git grep -nIE 'sk-ant-[A-Za-z0-9_-]{10,}|gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{30,}|AKIA[0-9A-Z]{16}|-----BEGIN [A-Z ]*PRIVATE KEY-----' \
  -- ':!scripts/comprobar-publico.sh' || true)
if [ -n "$secretos" ]; then
  echo "Posibles secretos:"
  echo "$secretos" | cut -d: -f1,2
  fallo=1
fi

[ "$fallo" -eq 0 ] && echo "Sin archivos prohibidos ni secretos reconocibles."
exit "$fallo"
