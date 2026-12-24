import { CalendarPlus, CalendarX, Check, ChevronLeft, ChevronRight, CircleAlert, Clock, Search, Sparkles, UserPlus, UserX, X, type LucideIcon } from "lucide-react";
import { useState } from "react";
import { message, useLoad } from "../api";
import { addDays, fLong, fTime, fullName } from "../format";
import { go } from "../router";
import { useSession } from "../session";
import type { Agenda, Appointment, ClientSummary } from "../types";
import { Banner, Button, Empty, IconButton, Loading, Sheet, TextField } from "../ui";

const STATUS: Record<Appointment["status"], { label: string; icon: LucideIcon; tone: string }> = {
  booked: { label: "Pendiente", icon: Clock, tone: "text-muted" },
  done: { label: "Hecha", icon: Check, tone: "text-ok" },
  cancelled: { label: "Cancelada", icon: X, tone: "text-muted" },
  no_show: { label: "No vino", icon: UserX, tone: "text-danger" },
};

export function Today({ selected }: { selected: number }) {
  const { owner } = useSession();
  const [day, setDay] = useState<string | null>(null);
  const { data, error } = useLoad<Agenda>(`/agenda${day ? `?date=${day}` : ""}`, 60_000);
  const [adding, setAdding] = useState(false);

  const list = data?.appointments ?? [];
  const isToday = data?.date === data?.today;
  // Media hora de margen: el que ya está en la silla sigue siendo «el siguiente».
  const next = isToday ? list.find((a) => a.status === "booked" && Date.parse(a.startsAt) > Date.now() - 30 * 60_000) : undefined;
  const shift = (n: number) => data && setDay(addDays(data.date, n) === data.today ? null : addDays(data.date, n));

  return (
    <>
      <div className="flex items-center gap-1 py-3">
        <div className="min-w-0 flex-1">
          <h1 className="font-display text-3xl">{!data ? "Agenda" : isToday ? "Hoy" : fLong(data.date)}</h1>
          {isToday && data && <p className="text-muted">{fLong(data.date)}</p>}
        </div>
        {owner && (
          <>
            {!isToday && data && (
              <Button kind="plain" className="!px-2" onClick={() => setDay(null)}>
                Hoy
              </Button>
            )}
            <IconButton icon={ChevronLeft} label="Día anterior" onClick={() => shift(-1)} />
            <IconButton icon={ChevronRight} label="Día siguiente" onClick={() => shift(1)} />
          </>
        )}
      </div>
      <Button kind="secondary" icon={CalendarPlus} className="mb-4 w-full" onClick={() => (owner ? setAdding(true) : go("/nuevo?cita=1"))}>
        Añadir cita
      </Button>
      {error && (
        <div className="mb-4">
          <Banner tone="danger" icon={CircleAlert}>
            {message(error)}
          </Banner>
        </div>
      )}
      {data?.mailWarning && (
        <div className="mb-4">
          <Banner tone="danger" icon={CircleAlert}>
            {data.mailWarning}
          </Banner>
        </div>
      )}
      {!data ? (
        !error && <Loading />
      ) : list.length === 0 ? (
        <Empty icon={CalendarX} title="No hay citas">
          Cuando añadas una cita aparecerá aquí con la ficha del cliente.
        </Empty>
      ) : (
        <>
          {next && (
            <section aria-label="Siguiente cita" className="mb-5">
              <h2 className="mb-2 text-[15px] font-semibold text-gold">Siguiente</h2>
              <Card a={next} big selected={next.clientId === selected} />
            </section>
          )}
          <ul className="grid grid-cols-1 gap-2.5" aria-label="Citas">
            {list
              .filter((a) => a !== next)
              .map((a) => (
                <li key={a.id}>
                  <Card a={a} selected={a.clientId === selected} />
                </li>
              ))}
          </ul>
        </>
      )}
      <Sheet open={adding} title="Añadir cita" onClose={() => setAdding(false)}>
        <PickClient onPick={(path) => (setAdding(false), go(path))} />
      </Sheet>
    </>
  );
}

function Card({ a, big, selected }: { a: Appointment; big?: boolean; selected: boolean }) {
  const late = a.status === "booked" && Date.parse(a.startsAt) < Date.now() - 90 * 60_000;
  const s = late ? { label: "Sin cerrar", icon: CircleAlert, tone: "text-gold" } : STATUS[a.status];
  const inner = (
    <>
      <span className={`shrink-0 font-semibold tabular-nums ${big ? "text-3xl" : "w-14 text-lg"}`}>{fTime(a.startsAt)}</span>
      <span className="min-w-0 flex-1">
        <span className={`line-clamp-2 font-medium leading-snug [overflow-wrap:anywhere] ${big ? "text-xl" : "text-[17px]"} ${a.status === "cancelled" ? "line-through" : ""}`}>{a.name}</span>
        <span className="block truncate text-[15px] text-muted">{[a.serviceName ?? "Sin servicio elegido", a.barberName].filter(Boolean).join(" · ")}</span>
        <span className={`mt-1 flex flex-wrap items-center gap-x-3 text-sm ${s.tone}`}>
          <span className="inline-flex items-center gap-1">
            <s.icon size={16} aria-hidden />
            {s.label}
          </span>
          {a.isNew && (
            <span className="inline-flex items-center gap-1 text-gold">
              <Sparkles size={16} aria-hidden />
              Primera vez
            </span>
          )}
          {!a.clientId && <span className="text-gold">Falta confirmar quién es</span>}
          {a.locked && <span className="text-muted">La ficha la abre el responsable</span>}
        </span>
      </span>
      {a.clientId && !a.locked && <ChevronRight size={20} className="shrink-0 text-muted" aria-hidden />}
    </>
  );
  const cls = `flex w-full items-center gap-4 rounded-2xl border-[1.5px] p-4 ${selected ? "border-gold bg-gold-soft" : big ? "border-gold bg-panel" : "border-line bg-panel"}`;
  if (!a.clientId || a.locked) return <div className={cls}>{inner}</div>;
  const q = new URLSearchParams();
  if (a.status !== "done") q.set("cita", String(a.id));
  if (a.status !== "done" && a.status !== "booked") q.set("estado", a.status);
  if (a.serviceId) q.set("servicio", String(a.serviceId));
  if (a.barberId) q.set("barbero", String(a.barberId));
  return (
    <a href={`#/cliente/${a.clientId}${q.has("cita") ? `?${q}` : ""}`} aria-current={selected || undefined} className={`${cls} hover:bg-raised`}>
      {inner}
    </a>
  );
}

function PickClient({ onPick }: { onPick: (path: string) => void }) {
  const [q, setQ] = useState("");
  const { data } = useLoad<ClientSummary[]>(`/clients?q=${encodeURIComponent(q)}`);
  return (
    <div className="space-y-4">
      <TextField label="Busca al cliente" type="search" value={q} onChange={setQ} placeholder="Nombre o teléfono" autoFocus />
      <ul className="max-h-64 divide-y divide-line overflow-y-auto rounded-xl border border-line">
        {data?.map((c) => (
          <li key={c.id}>
            <button type="button" className="flex min-h-14 w-full items-center gap-3 px-4 text-left hover:bg-raised" onClick={() => onPick(`/cliente/${c.id}/cita`)}>
              <span className="min-w-0 flex-1 truncate font-medium">{fullName(c)}</span>
              <span className="text-sm text-muted">{c.phone}</span>
            </button>
          </li>
        ))}
        {data?.length === 0 && (
          <li className="flex items-center gap-2 p-4 text-muted">
            <Search size={18} aria-hidden /> No hay nadie con ese nombre.
          </li>
        )}
      </ul>
      <Button kind="secondary" icon={UserPlus} className="w-full" onClick={() => onPick("/nuevo?cita=1")}>
        Es un cliente nuevo
      </Button>
    </div>
  );
}
