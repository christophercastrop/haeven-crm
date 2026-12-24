import { useEffect, useState, useSyncExternalStore } from "react";
import { Button, Sheet } from "./ui";

let dirty: (() => boolean) | null = null;
let current = location.hash;
let blocked: string | null = null;
const subs = new Set<() => void>();
const emit = () => subs.forEach((f) => f());

window.addEventListener("hashchange", () => {
  if (location.hash === current) return;
  if (dirty?.()) {
    // También frena el botón «atrás» del móvil.
    blocked = location.hash;
    history.replaceState(null, "", current || "#/hoy");
  } else {
    current = location.hash;
  }
  emit();
});
window.addEventListener("beforeunload", (e) => {
  if (dirty?.()) e.preventDefault();
});

export const go = (path: string) => {
  location.hash = path;
};

export function useRoute() {
  const hash = useSyncExternalStore((f) => (subs.add(f), () => subs.delete(f)), () => current);
  const [path = "", query = ""] = (hash.slice(1) || "/hoy").split("?");
  return { parts: path.split("/").filter(Boolean), query: new URLSearchParams(query), key: path };
}

/** Avisa antes de salir con cambios sin guardar. Devuelve cómo salir una vez guardado. */
export function useUnsaved(isDirty: boolean) {
  useEffect(() => {
    if (!isDirty) return;
    const f = () => true;
    dirty = f;
    return () => {
      if (dirty === f) dirty = null;
    };
  }, [isDirty]);
  return (path: string) => {
    dirty = null;
    go(path);
  };
}

export function LeaveGuard() {
  const [, tick] = useState(0);
  useEffect(() => {
    const f = () => tick((n) => n + 1);
    subs.add(f);
    return () => void subs.delete(f);
  }, []);
  const close = () => {
    blocked = null;
    emit();
  };
  return (
    <Sheet open={blocked !== null} title="Hay cambios sin guardar" onClose={close}>
      <p className="text-muted">Si sales ahora, se pierde lo que has escrito.</p>
      <div className="mt-5 grid gap-3">
        <Button onClick={close}>Seguir aquí</Button>
        <Button
          kind="danger"
          onClick={() => {
            const to = blocked!;
            blocked = null;
            dirty = null;
            location.hash = to;
            emit();
          }}
        >
          Salir sin guardar
        </Button>
      </div>
    </Sheet>
  );
}
