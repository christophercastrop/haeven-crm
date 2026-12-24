import { CircleAlert, ChevronRight, UserPlus, Users } from "lucide-react";
import { useDeferredValue, useState } from "react";
import { message, useLoad } from "../api";
import { fDay, fullName, plural } from "../format";
import { go } from "../router";
import type { ClientSummary } from "../types";
import { Banner, Button, Empty, Loading, TextField } from "../ui";

export function Clients({ selected }: { selected: number }) {
  const [q, setQ] = useState("");
  const query = useDeferredValue(q);
  const { data, error } = useLoad<ClientSummary[]>(`/clients?q=${encodeURIComponent(query)}`);
  return (
    <>
      <h1 className="py-3 font-display text-3xl">Clientes</h1>
      <div className="mb-4 space-y-4">
        <TextField label="Buscar" type="search" value={q} onChange={setQ} placeholder="Nombre, teléfono o email" />
        <Button kind="secondary" icon={UserPlus} className="w-full" onClick={() => go("/nuevo")}>
          Cliente nuevo
        </Button>
      </div>
      {error && (
        <Banner tone="danger" icon={CircleAlert}>
          {message(error)}
        </Banner>
      )}
      {!data ? (
        !error && <Loading />
      ) : data.length === 0 ? (
        <Empty icon={Users} title={q ? "No hay nadie con ese nombre" : "Todavía no hay clientes"}>
          {q ? "Prueba con el apellido o el teléfono." : "Se crean aquí o al añadir una cita."}
        </Empty>
      ) : (
        <ul className="grid grid-cols-1 gap-2.5">
          {data.map((c) => (
            <li key={c.id}>
              <a
                href={`#/cliente/${c.id}`}
                aria-current={c.id === selected || undefined}
                className={`flex min-h-16 items-center gap-3 rounded-2xl border-[1.5px] px-4 py-3 hover:bg-raised ${c.id === selected ? "border-gold bg-gold-soft" : "border-line bg-panel"}`}
              >
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-[17px] font-medium">{fullName(c)}</span>
                  <span className="block truncate text-[15px] text-muted">
                    {c.lastVisit ? `${plural(c.visitCount, "visita", "visitas")} · última ${fDay(c.lastVisit)}` : "Sin visitas"}
                  </span>
                  {c.pendingWithdrawal && (
                    <span className="mt-1 flex items-center gap-1 text-sm text-danger">
                      <CircleAlert size={16} aria-hidden /> Pide borrar datos
                    </span>
                  )}
                </span>
                <ChevronRight size={20} className="shrink-0 text-muted" aria-hidden />
              </a>
            </li>
          ))}
          {data.length === 50 && <li className="py-3 text-center text-muted">Se muestran 50. Busca para ver más.</li>}
        </ul>
      )}
    </>
  );
}
