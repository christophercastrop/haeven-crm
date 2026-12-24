import { CalendarDays, LogOut, Settings as Gear, Users, WifiOff } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { api, ApiError, message, onLocked, onPc, useLoad } from "./api";
import { go, LeaveGuard, useRoute } from "./router";
import { ClientScreen } from "./screens/Client";
import { Clients } from "./screens/Clients";
import { CloseVisit } from "./screens/CloseVisit";
import { Login, Setup } from "./screens/Login";
import { NewAppointment, NewClient } from "./screens/New";
import { Settings } from "./screens/Settings";
import { Today } from "./screens/Today";
import { SessionCtx, useSession } from "./session";
import type { Actor, Meta } from "./types";
import { Button, Empty, IconButton, Loading, Toasts } from "./ui";

/** El PC está a la vista de clientes y lo usan varias personas: sin tocarlo un rato, pide el PIN. */
const IDLE_MS = 10 * 60_000;
function useIdleLock(active: boolean, lock: () => void) {
  useEffect(() => {
    if (!active || !onPc) return;
    let last = Date.now();
    const events = ["pointerdown", "keydown", "wheel"] as const;
    // Se compara la hora, no un temporizador largo: así también bloquea al despertar de una suspensión.
    const look = () => {
      if (Date.now() - last > IDLE_MS) lock();
    };
    const touch = () => {
      look();
      last = Date.now();
    };
    events.forEach((e) => addEventListener(e, touch, { capture: true, passive: true }));
    document.addEventListener("visibilitychange", look);
    const timer = setInterval(look, 15_000);
    return () => {
      events.forEach((e) => removeEventListener(e, touch, { capture: true }));
      document.removeEventListener("visibilitychange", look);
      clearInterval(timer);
    };
  }, [active, lock]);
}

export function App() {
  const [me, setMe] = useState<Actor | null>(null);
  const [locked, setLocked] = useState(false);
  const [state, setState] = useState<"loading" | "login" | "setup" | "in" | "offline">("loading");

  const start = useCallback(async () => {
    try {
      const s = await api<{ needsSetup: boolean }>("GET", "/auth/start");
      if (s.needsSetup) return setState("setup");
      setMe(await api<Actor>("GET", "/auth/me"));
      setState("in");
    } catch (e) {
      setState(e instanceof ApiError && e.status === 401 ? "login" : "offline");
    }
  }, []);
  useEffect(() => void start(), [start]);
  useEffect(() => onLocked(() => setLocked(true)), []);

  const lock = useCallback(() => {
    setLocked(true);
    // La sesión se cierra en el servidor: tapar la pantalla no basta.
    void api("POST", "/auth/logout").catch(() => {});
  }, []);
  useIdleLock(state === "in" && !locked, lock);

  const enter = (a: Actor) => {
    setMe(a);
    setLocked(false);
    setState("in");
  };
  const leave = async () => {
    await api("POST", "/auth/logout").catch(() => {});
    setMe(null);
    go("/hoy");
    setState("login");
  };

  return (
    <Toasts>
      {state === "loading" && <Loading />}
      {state === "offline" && (
        <main className="mx-auto max-w-md p-6 pt-24">
          <Empty icon={WifiOff} title="No hay conexión con el PC">
            <p className="mb-4">Comprueba que el PC está encendido y que este dispositivo usa el WiFi del local.</p>
            <Button onClick={start}>Volver a intentarlo</Button>
          </Empty>
        </main>
      )}
      {state === "setup" && <Setup onDone={enter} onRecovered={start} />}
      {state === "login" && <Login onEnter={enter} />}
      {state === "in" && me && (
        <>
          {/* Con la sesión caducada se tapa la pantalla sin desmontarla: lo escrito sigue ahí si vuelve la misma persona. */}
          {locked && (
            <div className="fixed inset-0 z-40 overflow-y-auto bg-ink">
              <Login onEnter={enter} notice="Tu sesión ha terminado. Entra otra vez para seguir donde estabas." />
            </div>
          )}
          <div inert={locked}>
            <Shell key={me.id} me={me} onLeave={leave} />
          </div>
        </>
      )}
    </Toasts>
  );
}

function Shell({ me, onLeave }: { me: Actor; onLeave: () => void }) {
  const { data: meta, error } = useLoad<Meta>("/meta");
  if (!meta) return error ? <p role="alert" className="p-8 text-center text-danger">{message(error)}</p> : <Loading />;
  return (
    <SessionCtx value={{ me, meta }}>
      <Screens onLeave={onLeave} />
      <LeaveGuard />
    </SessionCtx>
  );
}

function useWide() {
  const q = "(min-width: 1024px)";
  const [wide, set] = useState(() => matchMedia(q).matches);
  useEffect(() => {
    const m = matchMedia(q);
    const f = () => set(m.matches);
    m.addEventListener("change", f);
    return () => m.removeEventListener("change", f);
  }, []);
  return wide;
}

function Screens({ onLeave }: { onLeave: () => void }) {
  const { me, owner } = useSession();
  const { parts, query, key } = useRoute();
  const wide = useWide();
  const [page = "hoy", idText, sub, visitText] = parts;
  const id = Number(idText);
  const [list, setList] = useState<"hoy" | "clientes">("hoy");
  useEffect(() => {
    if (page === "hoy" || page === "clientes") setList(page);
  }, [page]);
  useEffect(() => {
    scrollTo(0, 0);
  }, [key]);

  const from = owner && list === "clientes" ? "/clientes" : "/hoy";
  let detail = null;
  if (page === "cliente" && id) {
    const props = { id, query, back: from };
    if (sub === "visita") detail = <CloseVisit key={key} {...props} visitId={visitText ? Number(visitText) : undefined} />;
    else if (sub === "cita") detail = <NewAppointment key={key} {...props} />;
    else detail = <ClientScreen key={key} {...props} />;
  } else if (page === "nuevo") {
    detail = <NewClient key={key} withAppointment={query.has("cita")} back={from} />;
  }

  const listPage = page === "clientes" || (detail && list === "clientes") ? "clientes" : "hoy";
  const listEl = listPage === "clientes" && owner ? <Clients selected={id} /> : <Today selected={id} />;
  const nav = [
    { path: "/hoy", label: "Agenda", icon: CalendarDays, on: page !== "ajustes" && listPage === "hoy" },
    ...(owner
      ? [
          { path: "/clientes", label: "Clientes", icon: Users, on: page !== "ajustes" && listPage === "clientes" },
          { path: "/ajustes", label: "Ajustes", icon: Gear, on: page === "ajustes" },
        ]
      : []),
  ];

  if (wide) {
    return (
      <div className="grid min-h-dvh grid-cols-[13rem_minmax(0,1fr)]">
        <nav aria-label="Principal" className="sticky top-0 flex h-dvh flex-col border-r border-line bg-panel p-4">
          <p className="mb-8 px-3 pt-2 font-display text-2xl text-gold">Haeven</p>
          {nav.map((n) => (
            <a
              key={n.path}
              href={`#${n.path}`}
              aria-current={n.on ? "page" : undefined}
              className={`mb-1 flex min-h-12 items-center gap-3 rounded-xl px-3 ${n.on ? "bg-raised font-semibold text-cream" : "text-muted hover:text-cream"}`}
            >
              <n.icon size={22} className={n.on ? "text-gold" : ""} aria-hidden />
              {n.label}
            </a>
          ))}
          <div className="mt-auto border-t border-line pt-3">
            <p className="truncate px-3 text-sm text-muted">{me.name}</p>
            <Button kind="plain" icon={LogOut} onClick={onLeave} className="!justify-start !px-3">
              Salir
            </Button>
          </div>
        </nav>
        {page === "ajustes" && owner ? (
          <main className="mx-auto w-full max-w-3xl p-8">
            <Settings />
          </main>
        ) : (
          <div className="grid grid-cols-[minmax(20rem,25rem)_minmax(0,1fr)]">
            <div className="sticky top-0 h-dvh overflow-y-auto border-r border-line p-5">{listEl}</div>
            <main className="mx-auto w-full max-w-3xl p-6">
              {detail ?? (
                <div className="pt-24">
                  <Empty icon={Users} title="Elige un cliente">
                    Toca una cita o un nombre de la lista para ver su ficha aquí.
                  </Empty>
                </div>
              )}
            </main>
          </div>
        )}
      </div>
    );
  }

  if (detail) return <main className="mx-auto max-w-2xl px-4 pb-4">{detail}</main>;
  return (
    <>
      <header className="flex items-center justify-between px-4 pt-3">
        <p className="font-display text-xl text-gold">Haeven</p>
        <div className="flex items-center gap-1 text-sm text-muted">
          <span className="max-w-40 truncate">{me.name}</span>
          <IconButton icon={LogOut} label="Salir" onClick={onLeave} />
        </div>
      </header>
      <main className="mx-auto max-w-2xl px-4 pb-28">{page === "ajustes" && owner ? <Settings /> : listEl}</main>
      {nav.length > 1 && (
        <nav aria-label="Principal" className="fixed inset-x-0 bottom-0 z-20 grid grid-cols-3 border-t border-line bg-panel pb-[env(safe-area-inset-bottom)]">
          {nav.map((n) => (
            <a
              key={n.path}
              href={`#${n.path}`}
              aria-current={n.on ? "page" : undefined}
              className={`grid min-h-16 place-content-center justify-items-center gap-1 text-sm ${n.on ? "font-semibold text-gold" : "text-muted"}`}
            >
              <n.icon size={24} aria-hidden />
              {n.label}
            </a>
          ))}
        </nav>
      )}
    </>
  );
}
