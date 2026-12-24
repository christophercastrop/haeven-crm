import { Camera, CircleAlert, Heart, Images, ListPlus, NotebookPen, RotateCcw, Scissors, SlidersHorizontal, Trash2, Wallet } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { api, changed, message, randomId, shrinkPhoto, uploadPhoto, useLoad } from "../api";
import { euro, fDay, fullName, parseEuro, plural } from "../format";
import { useUnsaved } from "../router";
import { useSession } from "../session";
import type { ClientView, Service, Traits } from "../types";
import { Banner, Button, ChoiceCard, IconButton, Loading, Row, SaveBar, Section, Select, Sheet, TextField, useToast } from "../ui";
import { ConsentGate, Header, TraitEditor, traitChanges } from "./parts";

type Props = { id: number; query: URLSearchParams; back: string };
type Shot = { blob: Blob; url: string };

const price = (s: Service) => euro(s.priceCents) + (s.sessions > 1 ? ` · bono de ${s.sessions}` : "");

export function CloseVisit(p: Props) {
  const { data, error } = useLoad<ClientView>(`/clients/${p.id}`);
  if (data) return <Form {...p} v={data} />;
  return (
    <>
      <Header title="Cerrar visita" back={p.back} />
      {error ? <Banner tone="danger" icon={CircleAlert}>{message(error)}</Banner> : <Loading />}
    </>
  );
}

function Form({ id, query, v }: Props & { v: ClientView }) {
  const { meta, me, owner } = useSession();
  const toast = useToast();
  // Se fija al abrir: si los datos se recargan a mitad, no cambia de cita.
  const [appointment] = useState(() => Number(query.get("cita")) || v.openAppointment?.id || null);
  const [initial] = useState(() => {
    const s = Number(query.get("servicio")) || v.openAppointment?.serviceId;
    return s && meta.services.some((x) => x.id === s) ? [s] : [];
  });
  const [requestId] = useState(randomId);
  const [services, setServices] = useState<number[]>(initial);
  const [pay, setPay] = useState("treatwell");
  const [notes, setNotes] = useState("");
  const [topic, setTopic] = useState("");
  const [baseTraits] = useState(v.traits);
  const [traits, setTraits] = useState<Traits>(v.traits);
  const [barber, setBarber] = useState(String(me.id));
  const [total, setTotal] = useState("");
  const [shots, setShots] = useState<Shot[]>([]);
  const [all, setAll] = useState(false);
  const [tried, setTried] = useState(false);
  const [busy, setBusy] = useState(false);
  const [saved, setSaved] = useState<number | null>(null);
  const [failed, setFailed] = useState("");

  const urls = useRef<string[]>([]);
  useEffect(() => () => urls.current.forEach(URL.revokeObjectURL), []);

  // Los cuatro más usados, con el de la cita siempre a la vista. No se reordenan al marcar.
  const quick = useMemo(() => {
    const top = [...meta.services].sort((a, b) => b.uses - a.uses || a.id - b.id);
    return [...top.filter((s) => initial.includes(s.id)), ...top.filter((s) => !initial.includes(s.id))].slice(0, 4);
  }, [meta.services, initial]);
  const extra = meta.services.filter((s) => services.includes(s.id) && !quick.includes(s));

  const sum = meta.services.filter((s) => services.includes(s.id)).reduce((n, s) => n + s.priceCents, 0);
  const custom = total.trim() ? parseEuro(total) : null;
  const totalBad = !!total.trim() && custom === null;
  const shown = custom !== null ? Math.round(custom * 100) : sum;
  const edits = traitChanges(baseTraits, traits);
  const nEdits = Object.keys(edits).length;
  const dirty = !!(notes || topic || shots.length || nEdits || total || services.join() !== initial.join());
  const leave = useUnsaved(dirty);
  const toggle = (s: number) => setServices((l) => (l.includes(s) ? l.filter((x) => x !== s) : [...l, s]));

  const last = v.visits[0];
  const payLabel = meta.paymentMethods.find((m) => m.key === pay)!.label;

  const finish = () => {
    toast("Visita guardada");
    changed();
    leave(`/cliente/${id}`);
  };
  const sendPhotos = async (visitId: number) => {
    let left = shots;
    while (left[0]) {
      await uploadPhoto(id, left[0].blob, visitId);
      left = left.slice(1);
      setShots(left);
    }
  };
  const save = async () => {
    setTried(true);
    if (!services.length || totalBad) return;
    setBusy(true);
    setFailed("");
    let visit = saved;
    try {
      if (visit === null) {
        const r = await api<{ id: number }>("POST", `/clients/${id}/visits`, {
          requestId,
          serviceIds: services,
          paymentMethod: pay,
          appointmentId: appointment,
          cutNotes: notes,
          nextTopic: topic,
          traits: edits,
          ...(owner ? { barberId: Number(barber), totalEur: custom } : {}),
        });
        visit = r.id;
        setSaved(visit);
      }
      await sendPhotos(visit);
      finish();
    } catch (e) {
      setFailed(visit === null ? message(e) : `La visita está guardada, pero falta subir la foto. ${message(e)}`);
      setBusy(false);
    }
  };

  const addShots = async (files: FileList | null) => {
    const blobs = await Promise.all(Array.from(files ?? []).map(shrinkPhoto));
    const next = blobs.map((blob) => ({ blob, url: URL.createObjectURL(blob) }));
    urls.current.push(...next.map((s) => s.url));
    setShots((s) => [...s, ...next]);
  };

  return (
    <>
      <Header title={fullName(v.client)} sub="Cerrar visita" back={`/cliente/${id}?${query}`} />
      <div className="space-y-3" inert={saved !== null}>
        <Section icon={Scissors} title="Servicio" action={<span className="text-sm text-gold">Obligatorio</span>}>
          <div className="grid grid-cols-2 gap-2.5">
            {[...quick, ...extra].map((s) => (
              <ChoiceCard key={s.id} on={services.includes(s.id)} title={s.name} detail={price(s)} onClick={() => toggle(s.id)} />
            ))}
          </div>
          {tried && !services.length && (
            <p role="alert" className="mt-3 text-danger">
              Elige al menos un servicio para guardar.
            </p>
          )}
          {meta.services.length > 4 && (
            <Button kind="plain" icon={ListPlus} className="mt-1 w-full" onClick={() => setAll(true)}>
              Ver todos los servicios
            </Button>
          )}
          {!meta.services.length && <p className="text-muted">No hay servicios. El responsable los añade en Ajustes.</p>}
        </Section>

        <div className="overflow-hidden rounded-2xl border border-line bg-panel">
          <Row icon={Wallet} title="Pago" summary={payLabel}>
            <Select label="¿Cómo ha pagado?" value={pay} onChange={setPay} options={meta.paymentMethods.map((m) => ({ value: m.key, label: m.label }))} />
          </Row>
          <Row icon={Camera} title="Foto" summary={shots.length ? plural(shots.length, "foto lista", "fotos listas") : v.client.consents.photos ? "Añadir" : "Falta su permiso"}>
            <ConsentGate client={v.client} kind="photos">
              {shots.length > 0 && (
                <ul className="grid grid-cols-3 gap-2">
                  {shots.map((s, i) => (
                    <li key={s.url} className="relative">
                      <img src={s.url} alt={`Foto ${i + 1}`} className="aspect-square w-full rounded-xl object-cover" />
                      <span className="absolute right-1 top-1 rounded-xl bg-ink/80">
                        <IconButton icon={Trash2} label={`Quitar foto ${i + 1}`} onClick={() => setShots((l) => l.filter((x) => x !== s))} />
                      </span>
                    </li>
                  ))}
                </ul>
              )}
              <PhotoButtons onFiles={addShots} />
            </ConsentGate>
          </Row>
          <Row icon={NotebookPen} title="Notas" summary={notes || topic ? notes || topic : "Añadir"}>
            {last?.cutNotes && (
              <div className="rounded-xl border border-line bg-ink p-3">
                <p className="text-sm text-muted">Último corte, {fDay(last.visitedAt)}</p>
                <p className="mt-1 whitespace-pre-line [overflow-wrap:anywhere]">{last.cutNotes}</p>
                {notes !== last.cutNotes && (
                  <Button kind="secondary" icon={RotateCcw} className="mt-3" onClick={() => setNotes(last.cutNotes!)}>
                    Repetir las del último corte
                  </Button>
                )}
              </div>
            )}
            <TextField area label="Cómo se ha hecho el corte" value={notes} onChange={setNotes} maxLength={500} placeholder="Ejemplo: 2 a los lados, tijera arriba" />
            {v.client.consents.profile && (
              <TextField label="Tema para la próxima vez" value={topic} onChange={setTopic} maxLength={200} placeholder="Ejemplo: preguntarle por el viaje" />
            )}
          </Row>
          <Row
            icon={Heart}
            title="Preferencias"
            summary={!v.client.consents.profile ? "Falta su permiso" : nEdits ? plural(nEdits, "cambio", "cambios") : plural(Object.values(baseTraits).flat().length, "dato", "datos")}
          >
            <ConsentGate client={v.client} kind="profile">
              <TraitEditor value={traits} onChange={setTraits} />
            </ConsentGate>
          </Row>
          {owner && (
            <Row icon={SlidersHorizontal} title="Barbero e importe" summary={[meta.team.find((u) => String(u.id) === barber)?.name, custom !== null && euro(shown)].filter(Boolean).join(" · ")}>
              <Select label="¿Quién lo ha atendido?" value={barber} onChange={setBarber} options={meta.team.map((u) => ({ value: String(u.id), label: u.name }))} />
              <TextField label="Importe final (€)" inputMode="decimal" value={total} onChange={setTotal} placeholder={String(sum / 100)} help="Solo si no coincide con el precio de los servicios." error={totalBad ? "Escribe un número, por ejemplo 22 o 22,50." : null} />
            </Row>
          )}
        </div>
      </div>
      <SaveBar>
        {(failed || (tried && totalBad)) && (
          <p role="alert" className="mb-2 text-danger">
            {failed || "Revisa el importe final."}
          </p>
        )}
        <Button className="w-full text-lg" busy={busy} onClick={save}>
          {saved !== null ? "Volver a subir la foto" : services.length ? `Guardar visita · ${euro(shown)}` : "Guardar visita"}
        </Button>
        {saved !== null && !busy && (
          <Button kind="plain" className="w-full" onClick={finish}>
            Seguir sin la foto
          </Button>
        )}
      </SaveBar>
      <Sheet open={all} title="Todos los servicios" onClose={() => setAll(false)}>
        <AllServices chosen={services} toggle={toggle} />
        <div className="sticky bottom-0 -mx-5 -mb-5 border-t border-line bg-panel p-4">
          <Button className="w-full" onClick={() => setAll(false)}>
            {services.length ? `Listo · ${plural(services.length, "servicio", "servicios")}` : "Listo"}
          </Button>
        </div>
      </Sheet>
    </>
  );
}

const fold = (s: string) => s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

function AllServices({ chosen, toggle }: { chosen: number[]; toggle: (id: number) => void }) {
  const { meta } = useSession();
  const [q, setQ] = useState("");
  const list = meta.services.filter((s) => fold(`${s.category} ${s.name}`).includes(fold(q.trim())));
  const groups = [...new Set(list.map((s) => s.category))];
  return (
    <div className="space-y-5 pb-5">
      <TextField label="Buscar servicio" type="search" value={q} onChange={setQ} />
      {groups.map((g) => (
        <div key={g}>
          <h3 className="mb-2 font-semibold text-muted">{g}</h3>
          <div className="grid grid-cols-2 gap-2.5">
            {list
              .filter((s) => s.category === g)
              .map((s) => (
                <ChoiceCard key={s.id} on={chosen.includes(s.id)} title={s.name} detail={price(s)} onClick={() => toggle(s.id)} />
              ))}
          </div>
        </div>
      ))}
      {!list.length && <p className="py-6 text-center text-muted">Ningún servicio se llama así.</p>}
    </div>
  );
}

/** Cámara y galería por separado: con `capture`, Android no deja elegir una foto ya hecha. */
export function PhotoButtons({ onFiles, busy }: { onFiles: (f: FileList | null) => void; busy?: boolean }) {
  const cam = useRef<HTMLInputElement>(null);
  const gal = useRef<HTMLInputElement>(null);
  const input = (ref: typeof cam, label: string, extra: object) => (
    <input
      ref={ref}
      type="file"
      accept="image/*"
      hidden
      aria-label={label}
      onChange={(e) => {
        onFiles(e.target.files);
        e.target.value = "";
      }}
      {...extra}
    />
  );
  return (
    <div className="grid grid-cols-2 gap-2.5">
      <Button kind="secondary" icon={Camera} busy={busy} onClick={() => cam.current!.click()}>
        Hacer foto
      </Button>
      <Button kind="secondary" icon={Images} disabled={busy} onClick={() => gal.current!.click()}>
        Galería
      </Button>
      {input(cam, "Hacer foto", { capture: "environment" })}
      {input(gal, "Elegir de la galería", { multiple: true })}
    </div>
  );
}
