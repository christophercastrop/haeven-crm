import {
  CalendarPlus,
  Camera,
  Check,
  CircleAlert,
  Coffee,
  Download,
  Heart,
  History,
  IdCard,
  Images,
  MessageCircle,
  MessagesSquare,
  NotebookPen,
  Pencil,
  Phone,
  Repeat,
  Scissors,
  ShieldCheck,
  Sparkles,
  Trash2,
  TriangleAlert,
  UserCheck,
  UserX,
  X,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { api, changed, message, onPc, shrinkPhoto, uploadPhoto, useLoad } from "../api";
import { ago, euro, fDay, fTime, fullName, plural, recipeText } from "../format";
import { go, useUnsaved } from "../router";
import { useSession } from "../session";
import type { Client, ClientView, ConsentKind, Photo, Traits, Visit } from "../types";
import { Banner, Button, Empty, Loading, SaveBar, Section, Sheet, Switch, UNDO_MS, useToast } from "../ui";
import { PhotoButtons } from "./CloseVisit";
import { ClientFields, clientBody, clientErrors, toFields } from "./New";
import { CONSENTS, ConsentGate, Header, TraitEditor, traitChanges } from "./parts";

const TABS = [
  { key: "gustos", label: "Preferencias", icon: Heart },
  { key: "historial", label: "Historial", icon: History },
  { key: "fotos", label: "Fotos", icon: Images },
  { key: "datos", label: "Datos", icon: IdCard },
] as const;
type Tab = (typeof TABS)[number]["key"];

export function ClientScreen({ id, query, back }: { id: number; query: URLSearchParams; back: string }) {
  const { data: v, error } = useLoad<ClientView>(`/clients/${id}`);
  const [tab, setTab] = useState<Tab>("gustos");
  const [more, setMore] = useState(false);
  const { owner } = useSession();
  const toast = useToast();

  if (!v)
    return (
      <>
        <Header title="Ficha" back={back} />
        {error ? (
          <Banner tone="danger" icon={CircleAlert}>
            {message(error)}
          </Banner>
        ) : (
          <Loading />
        )}
      </>
    );

  // «No vino» o cancelada: se puede recuperar, pero no cerrar tal cual.
  const lost = query.get("estado");
  const cita = (!lost && Number(query.get("cita"))) || v.openAppointment?.id;
  const setStatus = async (status: string, text: string, stay = false) => {
    try {
      await api("PATCH", `/appointments/${stay ? query.get("cita") : cita}`, { status });
      toast(text);
      setMore(false);
      changed();
      const q = new URLSearchParams(query);
      q.delete("estado");
      go(stay ? `/cliente/${id}?${q}` : back);
    } catch (e) {
      toast(message(e), { bad: true });
    }
  };
  const sub = v.visitCount
    ? [plural(v.visitCount, "visita", "visitas"), `vino ${ago(v.daysSinceLastVisit!)}`, v.avgIntervalDays && `suele venir cada ${plural(v.avgIntervalDays, "día", "días")}`].filter(Boolean).join(" · ")
    : v.client.knownBefore
      ? "Ya era cliente · sin visitas en la app"
      : "Primera vez";

  return (
    <>
      <Header
        title={fullName(v.client)}
        sub={sub}
        back={back}
        action={
          v.client.phone &&
          (onPc ? (
            <p className="select-all text-lg tabular-nums">{v.client.phone}</p>
          ) : (
            <a
              href={`tel:${v.client.phone.replace(/[^\d+]/g, "")}`}
              aria-label={`Llamar al ${v.client.phone}`}
              title={`Llamar al ${v.client.phone}`}
              className="grid size-12 shrink-0 place-items-center rounded-xl border-[1.5px] border-edge bg-raised hover:border-cream"
            >
              <Phone size={20} aria-hidden />
            </a>
          ))
        }
      />
      <div className="space-y-3">
        {(lost === "no_show" || (lost === "cancelled" && owner)) && (
          <Banner
            icon={UserX}
            action={
              <Button kind="secondary" icon={UserCheck} onClick={() => setStatus("booked", "Cita recuperada", true)}>
                {lost === "no_show" ? "Sí ha venido" : "Recuperar la cita"}
              </Button>
            }
          >
            {lost === "no_show" ? "Esta cita está marcada como «No vino»." : "Esta cita está cancelada."}
          </Banner>
        )}
        {owner && <Withdrawals client={v.client} />}
        {v.traits.precaucion && (
          <Banner tone="danger" icon={TriangleAlert}>
            <strong>{v.traits.precaucion[0]}</strong>
          </Banner>
        )}
        <Briefing v={v} />
        <div className="grid grid-cols-[1fr_auto] gap-2.5">
          <Button icon={Scissors} className="text-lg" onClick={() => go(`/cliente/${id}/visita?${query}`)}>
            {cita ? "Cerrar visita" : "Registrar visita"}
          </Button>
          <Button kind="secondary" icon={CalendarPlus} aria-label="Opciones de cita" onClick={() => setMore(true)}>
            Cita
          </Button>
        </div>
        <div role="tablist" aria-label="Ficha" className="grid grid-cols-4 gap-1 rounded-2xl border border-line bg-panel p-1">
          {TABS.map((t, i) => (
            <button
              key={t.key}
              type="button"
              role="tab"
              id={`t-${t.key}`}
              aria-selected={tab === t.key}
              aria-controls="panel"
              tabIndex={tab === t.key ? 0 : -1}
              onClick={() => setTab(t.key)}
              onKeyDown={(e) => {
                const d = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
                if (!d) return;
                const n = TABS[(i + d + TABS.length) % TABS.length]!.key;
                setTab(n);
                document.getElementById(`t-${n}`)?.focus();
              }}
              className={`grid min-h-14 place-content-center justify-items-center gap-0.5 rounded-xl text-[13px] sm:text-sm ${tab === t.key ? "bg-raised font-semibold text-cream" : "text-muted hover:text-cream"}`}
            >
              <t.icon size={20} className={tab === t.key ? "text-gold" : ""} aria-hidden />
              {t.label}
            </button>
          ))}
        </div>
        {/* Se ocultan sin desmontar: cambiar de pestaña no pierde lo que se estaba editando. */}
        <div id="panel" role="tabpanel" aria-labelledby={`t-${tab}`}>
          <div hidden={tab !== "gustos"}>
            <Preferences v={v} />
          </div>
          {tab === "historial" && <Visits v={v} />}
          <div hidden={tab !== "fotos"}>
            <Photos v={v} />
          </div>
          <div hidden={tab !== "datos"}>
            <Data v={v} back={back} />
          </div>
        </div>
      </div>
      <Sheet open={more} title="Cita" onClose={() => setMore(false)}>
        <div className="grid gap-3">
          {v.openAppointment && <p className="text-muted">Tiene cita hoy a las {fTime(v.openAppointment.startsAt)}.</p>}
          <Button kind="secondary" icon={CalendarPlus} onClick={() => go(`/cliente/${id}/cita`)}>
            Darle otra cita
          </Button>
          {cita && (
            <>
              <Button kind="secondary" icon={UserX} onClick={() => setStatus("no_show", "Apuntado: no ha venido")}>
                No ha venido
              </Button>
              <Button kind="danger" icon={X} onClick={() => setStatus("cancelled", "Cita cancelada")}>
                Cancelar la cita
              </Button>
              <p className="text-sm text-muted">Esto no cambia nada en Treatwell.</p>
            </>
          )}
        </div>
      </Sheet>
    </>
  );
}

/** Lo que hay que saber en 10 segundos antes de atenderle. */
function Briefing({ v }: { v: ClientView }) {
  const { meta } = useSession();
  const toast = useToast();
  const [big, setBig] = useState(false);
  const [busy, setBusy] = useState(false);
  // Sin ningún corte ni barba, se enseña la última visita con su nombre, no como si fuera un corte.
  const last = v.lastCut ?? v.visits[0];
  const t = v.traits;
  const talk = [t.profesion, t.aficiones, t.equipo, t.familia].flatMap((x) => x ?? []);
  const topic = v.pendingTopic;
  const own = v.photos.find((p) => p.visitId === last?.id);
  const photo = own ?? v.photos[0];
  const recipe = last ? recipeText(meta.recipe, last.recipe) : "";
  const title = v.lastCut || !last ? "Último corte" : "Última visita";
  const img = photo && <img src={`/api/photos/${photo.id}?size=thumb`} alt={own ? title : `Foto del ${fDay(photo.createdAt)}`} className="size-28 rounded-xl object-cover" />;
  const done = async () => {
    setBusy(true);
    try {
      await api("POST", `/clients/${v.client.id}/topics/done`);
      toast("Tema quitado del resumen");
      changed();
    } catch (e) {
      toast(message(e), { bad: true });
    } finally {
      setBusy(false);
    }
  };
  return (
    <section aria-label="Resumen" className="overflow-hidden rounded-2xl border border-line bg-panel">
      <div className="flex gap-4 p-4">
        <div className="w-28 shrink-0">
          {img ? (
            v.lastCut ? (
              <button type="button" className="block" aria-label="Ampliar el último corte" onClick={() => setBig(true)}>
                {img}
              </button>
            ) : (
              img
            )
          ) : (
            <div className="grid size-28 place-content-center justify-items-center gap-1 rounded-xl border border-dashed border-edge text-sm text-muted">
              <Camera size={24} aria-hidden />
              Sin foto
            </div>
          )}
          {photo && !own && <p className="mt-1 text-center text-sm text-muted">De otra visita, {fDay(photo.createdAt)}</p>}
        </div>
        <div className="min-w-0 flex-1">
          <h2 className="text-sm text-muted">{last ? `${title}, ${fDay(last.visitedAt)}` : title}</h2>
          {last ? (
            <>
              <p className="text-lg font-semibold leading-snug [overflow-wrap:anywhere]">{last.services.map((s) => s.name).join(" + ")}</p>
              {recipe && <p className="[overflow-wrap:anywhere]">{recipe}</p>}
              {last.cutNotes && <p className="line-clamp-4 whitespace-pre-line [overflow-wrap:anywhere]">{last.cutNotes}</p>}
              {!recipe && !last.cutNotes && <p className="text-muted">Sin notas del corte</p>}
              <p className="mt-1 text-sm text-muted">Con {last.barberName}</p>
            </>
          ) : (
            <p className="text-lg">{v.client.knownBefore ? "Todavía no hay ninguno apuntado" : "Todavía no ha venido"}</p>
          )}
        </div>
      </div>
      {v.lastCut && (
        <div className="px-4 pb-4">
          <Button kind="secondary" icon={Repeat} className="w-full" onClick={() => setBig(true)}>
            Lo mismo que la última vez
          </Button>
          <LastCut open={big} cut={v.lastCut} photo={own} onClose={() => setBig(false)} />
        </div>
      )}
      <div className="grid grid-cols-2 border-t border-line">
        <Fact icon={Coffee} label="Ofrécele" value={t.bebida?.[0]} />
        <Fact icon={MessageCircle} label="Conversación" value={t.conversacion?.[0]} right />
        {topic && (
          <div className="col-span-2 flex flex-wrap items-center justify-between border-t border-line">
            <Fact icon={MessagesSquare} label="Pregúntale por" value={topic} />
            <Button kind="plain" icon={Check} busy={busy} onClick={done}>
              Ya lo hemos hablado
            </Button>
          </div>
        )}
        {[
          { icon: MessagesSquare, label: "De qué hablar", value: talk.join(", ") },
          { icon: Scissors, label: "Estilo habitual", value: t.estilo?.join(", ") },
          { icon: Sparkles, label: "Detalles del servicio", value: t.ambiente?.join(", ") },
          { icon: NotebookPen, label: "Notas", value: v.client.notes },
        ].map(
          (f) =>
            f.value && (
              <div key={f.label} className="col-span-2 border-t border-line">
                <Fact icon={f.icon} label={f.label} value={f.value} />
              </div>
            ),
        )}
      </div>
    </section>
  );
}

/** Foto y receta a pantalla completa, para leerlas desde el sillón. */
function LastCut({ open, cut, photo, onClose }: { open: boolean; cut: Visit; photo?: Photo; onClose: () => void }) {
  const { meta } = useSession();
  // Solo existe en conexiones seguras: funciona en el PC, no en un móvil que entra por http.
  useEffect(() => {
    if (!open || !("wakeLock" in navigator)) return;
    const lock = navigator.wakeLock.request("screen").catch(() => null);
    return () => void lock.then((l) => l?.release());
  }, [open]);
  const rows = meta.recipe.filter((d) => cut.recipe[d.key]);
  return (
    <Sheet full open={open} title="Último corte" onClose={onClose}>
      <p className="mb-4 text-lg text-muted">
        {cut.services.map((s) => s.name).join(" + ")} · {fDay(cut.visitedAt)} · con {cut.barberName}
      </p>
      <div className={`grid gap-6 ${photo ? "lg:grid-cols-2" : ""}`}>
        {photo && <img src={`/api/photos/${photo.id}`} alt="Último corte ampliado" className="max-h-[38dvh] w-full rounded-xl object-contain lg:max-h-[75dvh]" />}
        <div>
          {rows.length > 0 && (
            <table className="w-full text-left">
              <tbody>
                {rows.map((d) => (
                  <tr key={d.key} className="border-b border-line">
                    <th scope="row" className="py-3 pr-4 text-xl font-normal text-muted">
                      {d.label}
                    </th>
                    <td className="py-3 text-3xl font-semibold">{cut.recipe[d.key]}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
          {cut.cutNotes && <p className="mt-4 whitespace-pre-line text-2xl leading-snug [overflow-wrap:anywhere]">{cut.cutNotes}</p>}
          {!rows.length && !cut.cutNotes && <p className="text-xl text-muted">No se apuntó cómo se hizo.</p>}
        </div>
      </div>
    </Sheet>
  );
}

function Fact({ icon: Icon, label, value, right }: { icon: typeof Coffee; label: string; value?: string; right?: boolean }) {
  return (
    <div className={`flex gap-3 p-4 ${right ? "border-l border-line" : ""}`}>
      <Icon size={20} className="mt-0.5 shrink-0 text-muted" aria-hidden />
      <div className="min-w-0">
        <h3 className="text-sm text-muted">{label}</h3>
        <p className={`whitespace-pre-line [overflow-wrap:anywhere] ${value ? "text-[17px] font-medium" : "text-muted"}`}>{value ?? "Sin apuntar"}</p>
      </div>
    </div>
  );
}

function Preferences({ v }: { v: ClientView }) {
  const toast = useToast();
  const [edits, setEdits] = useState<Traits>({});
  const [busy, setBusy] = useState(false);
  const value = { ...v.traits, ...edits };
  const diff = traitChanges(v.traits, value);
  const dirty = Object.keys(diff).length > 0;
  useUnsaved(dirty);
  const save = async () => {
    setBusy(true);
    try {
      await api("PUT", `/clients/${v.client.id}/traits`, diff);
      toast("Preferencias guardadas");
      changed();
    } catch (e) {
      toast(message(e), { bad: true });
    } finally {
      setBusy(false);
    }
  };
  return (
    <ConsentGate client={v.client} kind="profile">
      <Section icon={Heart} title="Preferencias">
        <TraitEditor value={value} onChange={(t) => setEdits(traitChanges(v.traits, t))} />
      </Section>
      {dirty && (
        <SaveBar>
          <Button className="w-full" busy={busy} onClick={save}>
            Guardar preferencias
          </Button>
        </SaveBar>
      )}
    </ConsentGate>
  );
}

function Visits({ v }: { v: ClientView }) {
  const { meta } = useSession();
  if (!v.visits.length)
    return (
      <Empty icon={History} title="Sin visitas todavía">
        Aparecerán aquí al cerrar cada visita.
      </Empty>
    );
  return (
    <ol className="grid grid-cols-1 gap-2.5">
      {v.visits.map((x) => (
        <li key={x.id} className="rounded-2xl border border-line bg-panel p-4">
          <div className="flex justify-between gap-3">
            <p className="font-semibold">{fDay(x.visitedAt)}</p>
            {x.totalCents !== undefined && <p className="font-semibold tabular-nums">{euro(x.totalCents)}</p>}
          </div>
          <p className="[overflow-wrap:anywhere]">{x.services.map((s) => s.name).join(" + ")}</p>
          <p className="text-[15px] text-muted">
            {[
              `Con ${x.barberName}`,
              meta.paymentMethods.find((m) => m.key === x.paymentMethod)?.label,
              ...new Set(x.services.map((s) => s.coveredBy && { subscription: "Incluido en su plan", voucher: "Sesión de bono" }[s.coveredBy])),
              x.edited && "Corregida",
            ]
              .filter(Boolean)
              .join(" · ")}
          </p>
          {Object.keys(x.recipe).length > 0 && <p className="mt-2 [overflow-wrap:anywhere]">{recipeText(meta.recipe, x.recipe)}</p>}
          {x.cutNotes && <p className="mt-2 whitespace-pre-line border-l-2 border-edge pl-3 [overflow-wrap:anywhere]">{x.cutNotes}</p>}
          {x.canEdit && (
            <Button kind="plain" icon={Pencil} className="-mb-2 !px-0" aria-label={`Corregir la visita del ${fDay(x.visitedAt)}`} onClick={() => go(`/cliente/${v.client.id}/visita/${x.id}`)}>
              Corregir
            </Button>
          )}
        </li>
      ))}
      {v.visitCount > v.visits.length && <li className="py-2 text-center text-muted">Se muestran las últimas {v.visits.length}.</li>}
    </ol>
  );
}

function Photos({ v }: { v: ClientView }) {
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const [open, setOpen] = useState<Photo | null>(null);
  const [hidden, setHidden] = useState<number[]>([]);
  const pending = useRef(new Map<number, ReturnType<typeof setTimeout>>());

  // Si se cierra la app antes de que pase el tiempo de «Deshacer», el borrado se envía igualmente.
  useEffect(() => {
    const flush = () => {
      for (const [id, t] of pending.current) {
        clearTimeout(t);
        void api("DELETE", `/photos/${id}`, undefined, { keepalive: true }).then(changed, () => {});
      }
      pending.current.clear();
    };
    addEventListener("pagehide", flush);
    return () => {
      removeEventListener("pagehide", flush);
      flush();
    };
  }, []);

  const remove = (id: number) => {
    setOpen(null);
    setHidden((h) => [...h, id]);
    const back = () => setHidden((h) => h.filter((x) => x !== id));
    pending.current.set(
      id,
      setTimeout(async () => {
        pending.current.delete(id);
        try {
          await api("DELETE", `/photos/${id}`);
          changed();
        } catch (e) {
          back();
          toast(message(e), { bad: true });
        }
      }, UNDO_MS),
    );
    toast("Foto borrada", {
      undo: () => {
        clearTimeout(pending.current.get(id));
        pending.current.delete(id);
        back();
      },
    });
  };
  const add = async (files: FileList | null) => {
    setBusy(true);
    try {
      for (const f of Array.from(files ?? [])) await uploadPhoto(v.client.id, await shrinkPhoto(f));
      if (files?.length) toast(files.length > 1 ? "Fotos guardadas" : "Foto guardada");
    } catch (e) {
      toast(message(e), { bad: true });
    } finally {
      setBusy(false);
      changed();
    }
  };
  const list = v.photos.filter((p) => !hidden.includes(p.id));
  return (
    <ConsentGate client={v.client} kind="photos">
      <Section icon={Images} title="Fotos">
        <PhotoButtons onFiles={add} busy={busy} />
        {list.length ? (
          <ul className="mt-4 grid grid-cols-3 gap-2 sm:grid-cols-4">
            {list.map((p) => (
              <li key={p.id}>
                <button type="button" className="block w-full" onClick={() => setOpen(p)} aria-label={`Ver foto del ${fDay(p.createdAt)}`}>
                  <img src={`/api/photos/${p.id}?size=thumb`} alt="" loading="lazy" className="aspect-square w-full rounded-xl object-cover" />
                  <span className="mt-1 block text-sm text-muted">{fDay(p.createdAt)}</span>
                </button>
              </li>
            ))}
          </ul>
        ) : (
          <p className="mt-4 text-muted">Todavía no hay fotos.</p>
        )}
      </Section>
      <Sheet open={!!open} title={open ? fDay(open.createdAt) : ""} onClose={() => setOpen(null)}>
        {open && (
          <>
            <img src={`/api/photos/${open.id}`} alt={`Corte del ${fDay(open.createdAt)}`} className="max-h-[60dvh] w-full rounded-xl object-contain" />
            <Button kind="danger" icon={Trash2} className="mt-4 w-full" onClick={() => remove(open.id)}>
              Borrar foto
            </Button>
          </>
        )}
      </Sheet>
    </ConsentGate>
  );
}

function Withdrawals({ client }: { client: Client }) {
  const [ask, setAsk] = useState<ConsentKind | null>(null);
  return (
    <>
      {CONSENTS.filter((c) => client.withdrawals[c.kind]).map((c) => (
        <Banner
          key={c.kind}
          tone="danger"
          icon={CircleAlert}
          action={
            <Button kind="danger" onClick={() => setAsk(c.kind)}>
              Revisar
            </Button>
          }
        >
          El cliente ha retirado un permiso: <strong>{c.label.toLowerCase()}</strong>.
        </Banner>
      ))}
      <Withdraw client={client} kind={ask} onClose={() => setAsk(null)} />
    </>
  );
}

function Withdraw({ client, kind, onClose }: { client: Client; kind: ConsentKind | null; onClose: () => void }) {
  const { owner } = useSession();
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const c = CONSENTS.find((x) => x.kind === kind);
  const send = async (granted: boolean) => {
    setBusy(true);
    try {
      const r = await api<{ outcome: string }>("PUT", `/clients/${client.id}/consents/${kind}`, { granted });
      toast({ granted: "Permiso mantenido", withdrawn: "Permiso retirado", requested: "Apuntado. Lo revisará el responsable." }[r.outcome]!);
      changed();
      onClose();
    } catch (e) {
      toast(message(e), { bad: true });
    } finally {
      setBusy(false);
    }
  };
  return (
    <Sheet open={!!c} title="Retirar permiso" onClose={onClose}>
      {c && (
        <>
          <p>
            {c.label}.{" "}
            {!owner
              ? "Desde ahora no se podrá añadir nada más. El responsable revisará y borrará lo guardado."
              : c.lost
                ? `Se borrarán ${c.lost}. No se puede deshacer.`
                : "Dejará de aparecer para llamadas y mensajes."}
          </p>
          <div className="mt-5 grid gap-3">
            <Button kind="danger" busy={busy} onClick={() => send(false)}>
              {owner && c.lost ? "Retirar y borrar" : "Retirar permiso"}
            </Button>
            {client.withdrawals[c.kind] && (
              <Button kind="secondary" disabled={busy} onClick={() => send(true)}>
                Fue un error: mantener el permiso
              </Button>
            )}
          </div>
        </>
      )}
    </Sheet>
  );
}

function Data({ v, back }: { v: ClientView; back: string }) {
  const { owner } = useSession();
  const toast = useToast();
  const c = v.client;
  const [edit, setEdit] = useState<ReturnType<typeof toFields> | null>(null);
  const value = edit ?? toFields(c);
  const dirty = JSON.stringify(value) !== JSON.stringify(toFields(c));
  const leave = useUnsaved(dirty);
  const [tried, setTried] = useState(false);
  const [busy, setBusy] = useState(false);
  const [ask, setAsk] = useState<ConsentKind | null>(null);
  const [del, setDel] = useState(false);
  const errors = clientErrors(value);

  const run = async (f: () => Promise<unknown>) => {
    setBusy(true);
    try {
      await f();
    } catch (e) {
      toast(message(e), { bad: true });
    } finally {
      setBusy(false);
    }
  };
  const save = () => {
    setTried(true);
    if (Object.keys(errors).length) return;
    void run(async () => {
      await api("PATCH", `/clients/${c.id}`, clientBody(value));
      toast("Datos guardados");
      setEdit(null);
      changed();
    });
  };
  return (
    <div className="space-y-3">
      <Section icon={IdCard} title="Datos">
        <ClientFields value={value} onChange={setEdit} errors={tried ? errors : {}} notes={c.consents.profile} />
      </Section>
      {dirty && (
        <SaveBar>
          <Button className="w-full" busy={busy} onClick={save}>
            Guardar datos
          </Button>
        </SaveBar>
      )}
      <Section icon={ShieldCheck} title="Permisos del cliente">
        <div className="divide-y divide-line">
          {CONSENTS.map((x) => (
            <Switch
              key={x.kind}
              label={x.label}
              help={c.withdrawals[x.kind] ? "Retirado. Pendiente de que lo revise el responsable." : x.help}
              on={c.consents[x.kind]}
              disabled={busy || (c.withdrawals[x.kind] && !owner)}
              onChange={(on) =>
                on && !c.withdrawals[x.kind]
                  ? run(async () => {
                      await api("PUT", `/clients/${c.id}/consents/${x.kind}`, { granted: true });
                      toast("Permiso guardado");
                      changed();
                    })
                  : setAsk(x.kind)
              }
            />
          ))}
        </div>
      </Section>
      {owner && (
        <Section icon={Download} title="Si el cliente pide sus datos">
          <div className="grid gap-3 sm:grid-cols-2">
            <a href={`/api/clients/${c.id}/export`} download className="inline-flex min-h-12 items-center justify-center gap-2 rounded-xl border-[1.5px] border-edge bg-raised px-5 hover:border-cream">
              <Download size={20} aria-hidden /> Descargar todo
            </a>
            <Button kind="danger" icon={Trash2} onClick={() => setDel(true)}>
              Borrar cliente
            </Button>
          </div>
        </Section>
      )}
      <Withdraw client={c} kind={ask} onClose={() => setAsk(null)} />
      <Sheet open={del} title="Borrar cliente" onClose={() => setDel(false)}>
        <p>
          Se borran la ficha, las visitas y las fotos de <strong>{fullName(c)}</strong>. No se puede deshacer. Las copias de seguridad antiguas lo conservan hasta que caducan.
        </p>
        <Button
          kind="danger"
          icon={Trash2}
          busy={busy}
          className="mt-5 w-full"
          onClick={() =>
            run(async () => {
              await api("DELETE", `/clients/${c.id}`);
              toast("Cliente borrado");
              leave(back);
              changed();
            })
          }
        >
          Borrar definitivamente
        </Button>
      </Sheet>
    </div>
  );
}
