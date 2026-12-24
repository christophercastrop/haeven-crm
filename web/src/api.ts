import { useCallback, useEffect, useRef, useState } from "react";

export class ApiError extends Error {
  constructor(
    public status: number,
    message: string,
  ) {
    super(message);
  }
}

/** La app abierta en el propio PC de la barbería, no en un móvil. */
export const onPc = ["localhost", "127.0.0.1", "[::1]"].includes(location.hostname);

const bus = new EventTarget();

/** La sesión ha caducado: App muestra la entrada encima, sin perder lo que se estaba escribiendo. */
export const onLocked = (f: () => void) => subscribe("locked", f);
/** Avisa a las pantallas abiertas de que algo ha cambiado en el servidor. */
export const changed = () => bus.dispatchEvent(new Event("changed"));

function subscribe(name: string, f: () => void) {
  bus.addEventListener(name, f);
  return () => bus.removeEventListener(name, f);
}

export async function api<T = void>(method: string, path: string, body?: unknown, init?: RequestInit): Promise<T> {
  const form = body instanceof FormData;
  let res: Response;
  try {
    res = await fetch(`/api${path}`, {
      method,
      headers: { "x-haeven": "1", ...(body !== undefined && !form ? { "content-type": "application/json" } : {}) },
      body: form ? body : body === undefined ? undefined : JSON.stringify(body),
      ...init,
    });
  } catch {
    throw new ApiError(0, "No hay conexión con el PC de la barbería. Comprueba el WiFi y vuelve a intentarlo.");
  }
  if (!res.ok) {
    const msg = await res.json().then((v) => v.error as string, () => "Algo ha fallado. Vuelve a intentarlo.");
    if (res.status === 401 && !path.startsWith("/auth/")) bus.dispatchEvent(new Event("locked"));
    throw new ApiError(res.status, msg);
  }
  return (res.status === 204 ? undefined : await res.json()) as T;
}

export const message = (e: unknown) => (e instanceof Error ? e.message : "Algo ha fallado. Vuelve a intentarlo.");

/** Carga y recarga cuando cambian los datos o se vuelve a la app. */
export function useLoad<T>(path: string | null, everyMs?: number) {
  const [data, setData] = useState<{ path: string; value: T } | null>(null);
  const [error, setError] = useState<ApiError | null>(null);
  const seq = useRef(0);
  const reload = useCallback(async () => {
    if (!path) return;
    const n = ++seq.current;
    try {
      const value = await api<T>("GET", path);
      if (n === seq.current) {
        setData({ path, value });
        setError(null);
      }
    } catch (e) {
      if (n === seq.current) setError(e as ApiError);
    }
  }, [path]);
  useEffect(() => {
    void reload();
    const focus = () => document.visibilityState === "visible" && void reload();
    const off = subscribe("changed", reload);
    document.addEventListener("visibilitychange", focus);
    const timer = everyMs ? setInterval(focus, everyMs) : undefined;
    return () => {
      off();
      document.removeEventListener("visibilitychange", focus);
      clearInterval(timer);
      seq.current++;
    };
  }, [reload, everyMs]);
  // Nunca se enseñan los datos de la ficha anterior mientras llega la nueva.
  return { data: data && data.path === path ? data.value : null, error, reload };
}

/** randomUUID no existe en http://192.168.x.x; esto sí. */
export const randomId = () => Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, "0")).join("");

/** Reduce la foto en el móvil: sube antes por WiFi y convierte HEIC a JPEG en iPhone. */
export async function shrinkPhoto(file: File): Promise<Blob> {
  try {
    const bmp = await createImageBitmap(file, { imageOrientation: "from-image" });
    const k = Math.min(1, 1600 / Math.max(bmp.width, bmp.height));
    const c = document.createElement("canvas");
    c.width = Math.round(bmp.width * k);
    c.height = Math.round(bmp.height * k);
    c.getContext("2d")!.drawImage(bmp, 0, 0, c.width, c.height);
    bmp.close();
    return await new Promise((ok, ko) => c.toBlob((b) => (b ? ok(b) : ko()), "image/jpeg", 0.88));
  } catch {
    return file; // El servidor la valida igualmente.
  }
}

export function uploadPhoto(clientId: number, photo: Blob, visitId?: number) {
  const f = new FormData();
  if (visitId) f.append("visitId", String(visitId));
  f.append("photo", photo, "foto.jpg");
  return api<{ id: number }>("POST", `/clients/${clientId}/photos`, f);
}
