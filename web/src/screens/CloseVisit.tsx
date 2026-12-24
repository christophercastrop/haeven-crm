import { Ban, Camera, CircleAlert, Heart, Images, ListPlus, NotebookPen, RotateCcw, Scissors, SlidersHorizontal, Trash2, Wallet } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { api, changed, message, randomId, shrinkPhoto, uploadPhoto, useLoad } from "../api";
import { euro, fDay, fullName, parseEuro, plural, recipeText } from "../format";
import { useUnsaved } from "../router";
import { useSession } from "../session";
import type { ClientView, Covered, Recipe, Service, Traits, Visit } from "../types";
import { Banner, Button, Chip, ChoiceCard, IconButton, Loading, Row, SaveBar, Section, Select, Sheet, TextField, useToast } from "../ui";
import { ConsentGate, Header, TraitEditor, traitChanges } from "./parts";

type Props = { id: number; query: URLSearchParams; back: string; visitId?: number };
type Shot = { blob: Blob; url: string };

const price = (s: Service) => euro(s.priceCents) + (s.sessions > 1 ? ` · bono de ${s.sessions}` : "");

/** Con `visitId` corrige una visita ya guardada; sin él, cierra una nueva. */
export function CloseVisit(p: Props) {
  const { data, error } = useLoad<ClientView>(`/clients/${p.id}`);
  const old = data?.visits.find((x) => x.id === p.visitId);
  // Se fija al abrir: tras anularla o guardarla, la recarga no debe desmontar el formulario.
  const [first, setFirst] = useState<Visit>();
  if (old && !first) setFirst(old);
  const editing = first ?? old;
  if (data && (p.visitId === undefined || editing?.canEdit)) return <Form {...p} v={data} old={editing} />;
  return (
    <>
      <Header title={p.visitId ? "Corregir visita" : "Cerrar visita"} back={data ? `/cliente/${p.id}` : p.back} />
      {data ? (
        <Banner icon={CircleAlert}>Ya no puedes corregir esta visita. Pídeselo al responsable.</Banner>
      ) : error ? (
        <Banner tone="danger" icon={CircleAlert}>
          {message(error)}
        </Banner>
      ) : (
        <Loading />
      )}
    </>
  );
}

const COVER = [
  { value: "", label: "Lo paga ahora" },
  { value: "subscription", label: "Incluido en su plan" },
  { value: "voucher", label: "Sesión de un bono" },
];

function Form({ id, query, v, old }: Props & { v: ClientView; old?: Visit }) {
  const { meta, me, owner } = useSession();
  const toast = useToast();
  // Se fija al abrir: si los datos se recargan a mitad, no cambia de cita.
  const [appointment] = useState(() => (old ? null : Number(query.get("cita")) || v.openAppointment?.id || null));
  // Al corregir, lo que ya tenía la visita conserva su precio y sigue ahí aunque ya no se ofrezca.
  const catalog = useMemo<Service[]>(() => {
    const had = old?.services ?? [];
    const now = meta.services.map((s) => ({ ...s, priceCents: had.find((x) => x.id === s.id)?.priceCents ?? s.priceCents }));
    const gone = had.filter((x) => !now.some((s) => s.id === x.id));
    return [
      ...now,
      ...gone.map((x) => ({ id: x.id, name: x.name, category: "Ya no se ofrece", priceCents: x.priceCents ?? 0, durationMin: null, sessions: 1, active: false, uses: 0, kind: "other" as const })),
    ];
  }, [meta.services, old]);
  const [initial] = useState(() => {
    if (old) return old.services.map((s) => s.id);
    const s = Number(query.get("servicio")) || v.openAppointment?.serviceId;
    return s && meta.services.some((x) => x.id === s) ? [s] : [];
  });
  const [requestId] = useState(randomId);
  const [services, setServices] = useState<number[]>(initial);
  const [firstPay] = useState(() => (meta.paymentMethods.some((m) => m.key === old?.paymentMethod) ? old!.paymentMethod! : "treatwell"));
  const [pay, setPay] = useState(firstPay);
  const [firstCovered] = useState(() => Object.fromEntries(old?.services.flatMap((s) => (s.coveredBy ? [[s.id, s.coveredBy]] : [])) ?? []) as Record<number, Covered>);
  const [covered, setCovered] = useState(firstCovered);
  const [recipe, setRecipe] = useState<Recipe>(old?.recipe ?? {});
  const [notes, setNotes] = useState(old?.cutNotes ?? "");
  const [topic, setTopic] = useState(old?.nextTopic ?? "");
  const [cancelling, setCancelling] = useState(false);
  const [baseTraits] = useState(v.traits);
  const [traits, setTraits] = useState<Traits>(v.traits);
  const [firstBarber] = useState(() => {
    const b = old?.barberId ?? (Number(query.get("barbero")) || v.openAppointment?.barberId);
    return String(owner && b && (old || meta.team.some((u) => u.id === b)) ? b : me.id);
  });
  const [barber, setBarber] = useState(firstBarber);
  const team = meta.team.map((u) => ({ value: String(u.id), label: u.name }));
  if (old && !team.some((u) => u.value === String(old.barberId))) team.push({ value: String(old.barberId), label: old.barberName });
  const [firstTotal] = useState(() => {
    const base = old?.services.reduce((n, s) => n + (s.coveredBy ? 0 : (s.priceCents ?? 0)), 0);
    return owner && old?.totalCents !== undefined && old.totalCents !== base ? String(old.totalCents / 100).replace(".", ",") : "";
  });
  const [total, setTotal] = useState(firstTotal);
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
  const chosen = catalog.filter((s) => services.includes(s.id));
  const extra = catalog.filter((s) => services.includes(s.id) && !quick.some((q) => q.id === s.id));

  const usable = chosen.filter((s) => s.sessions === 1);
  const isCovered = (s: Service) => s.sessions === 1 && !!covered[s.id];
  const sum = chosen.reduce((n, s) => n + (isCovered(s) ? 0 : s.priceCents), 0);
  const custom = total.trim() ? parseEuro(total) : null;
  const totalBad = !!total.trim() && custom === null;
  const shown = custom !== null ? Math.round(custom * 100) : sum;
  const free = chosen.length > 0 && chosen.every(isCovered) && shown === 0;
  const cut = chosen.some((s) => s.kind === "cut" || s.kind === "both");
  const beard = chosen.some((s) => s.kind === "beard" || s.kind === "both");
  const defs = meta.recipe.filter((d) => (d.key === "barba" ? beard : cut));
  const sentRecipe = Object.fromEntries(defs.flatMap((d) => (recipe[d.key] ? [[d.key, recipe[d.key]!]] : [])));
  const edits = traitChanges(baseTraits, traits);
  const nEdits = Object.keys(edits).length;
  const same = (a: object, b: object) => JSON.stringify(a) === JSON.stringify(b);
  const dirty =
    notes !== (old?.cutNotes ?? "") ||
    topic !== (old?.nextTopic ?? "") ||
    total !== firstTotal ||
    pay !== firstPay ||
    barber !== firstBarber ||
    !!(shots.length || nEdits) ||
    !same(covered, firstCovered) ||
    !same(recipe, old?.recipe ?? {}) ||
    services.join() !== initial.join();
  const leave = useUnsaved(dirty);
  const toggle = (s: number) => setServices((l) => (l.includes(s) ? l.filter((x) => x !== s) : [...l, s]));

  const last = v.lastCut?.id === old?.id ? null : v.lastCut;
  const payLabel = free ? "Incluido, no paga nada" : meta.paymentMethods.find((m) => m.key === pay)!.label + (usable.some(isCovered) ? " · una parte incluida" : "");

  const finish = () => {
    toast(old ? "Visita corregida" : "Visita guardada");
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
    const body = {
      serviceIds: services,
      covered: Object.fromEntries(chosen.filter(isCovered).map((s) => [s.id, covered[s.id]])),
      recipe: sentRecipe,
      paymentMethod: pay,
      cutNotes: notes,
      nextTopic: topic,
      ...(owner ? { barberId: Number(barber), totalEur: custom } : {}),
    };
    try {
      if (old) {
        await api("PUT", `/visits/${old.id}`, body);
        return finish();
      }
      if (visit === null) {
        const r = await api<{ id: number }>("POST", `/clients/${id}/visits`, {
          ...body,
          requestId,
          appointmentId: appointment,
          traits: edits,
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
      <Header title={fullName(v.client)} sub={old ? `Corregir la visita del ${fDay(old.visitedAt)}` : "Cerrar visita"} back={`/cliente/${id}?${query}`} />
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
            {!free && <Select label="¿Cómo ha pagado?" value={pay} onChange={setPay} options={meta.paymentMethods.map((m) => ({ value: m.key, label: m.label }))} />}
            {usable.map((s) => (
              <Select key={s.id} label={`¿Paga hoy «${s.name}»?`} value={covered[s.id] ?? ""} onChange={(x) => setCovered(({ [s.id]: _, ...rest }) => (x ? { ...rest, [s.id]: x as Covered } : rest))} options={COVER} />
            ))}
          </Row>
          {!old && (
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
          )}
          <Row icon={NotebookPen} title={defs.length ? "Corte" : "Notas"} summary={[recipeText(defs, sentRecipe), notes, topic].find(Boolean) || "Añadir"}>
            {defs.length > 0 && last && (last.cutNotes || Object.keys(last.recipe).length > 0) && (
              <div className="rounded-xl border border-line bg-ink p-3">
                <p className="text-sm text-muted">Último corte, {fDay(last.visitedAt)}</p>
                <p className="mt-1 [overflow-wrap:anywhere]">{recipeText(meta.recipe, last.recipe)}</p>
                {last.cutNotes && <p className="mt-1 whitespace-pre-line [overflow-wrap:anywhere]">{last.cutNotes}</p>}
                <Button
                  kind="secondary"
                  icon={RotateCcw}
                  className="mt-3 w-full"
                  onClick={() => {
                    setRecipe((r) => ({ ...r, ...last.recipe }));
                    if (last.cutNotes) setNotes(last.cutNotes);
                  }}
                >
                  Igual que la última vez
                </Button>
              </div>
            )}
            {defs.map((d) => (
              <fieldset key={d.key}>
                <legend className="mb-2 text-[15px] font-medium">{d.label}</legend>
                <div className="flex flex-wrap gap-2">
                  {d.options.map((o) => (
                    <Chip key={o} on={recipe[d.key] === o} onClick={() => setRecipe(({ [d.key]: was, ...rest }) => (was === o ? rest : { ...rest, [d.key]: o }))}>
                      {o}
                    </Chip>
                  ))}
                </div>
              </fieldset>
            ))}
            <TextField
              area
              label={defs.length ? "Algo más sobre el corte" : "Notas de la visita"}
              value={notes}
              onChange={setNotes}
              maxLength={500}
              placeholder={defs.length ? "Ejemplo: remolino en la coronilla" : undefined}
            />
            {(v.client.consents.profile || old?.nextTopic) && (
              <TextField label="Tema para la próxima vez" value={topic} onChange={setTopic} maxLength={200} placeholder="Ejemplo: preguntarle por el viaje" />
            )}
          </Row>
          {!old && (
            <Row
              icon={Heart}
              title="Preferencias"
              summary={!v.client.consents.profile ? "Falta su permiso" : nEdits ? plural(nEdits, "cambio", "cambios") : plural(Object.values(baseTraits).flat().length, "dato", "datos")}
            >
              <ConsentGate client={v.client} kind="profile">
                <TraitEditor value={traits} onChange={setTraits} />
              </ConsentGate>
            </Row>
          )}
          {owner && (
            <Row icon={SlidersHorizontal} title="Barbero e importe" summary={[team.find((u) => u.value === barber)?.label, custom !== null && euro(shown)].filter(Boolean).join(" · ")}>
              <Select label="¿Quién lo ha atendido?" value={barber} onChange={setBarber} options={team} />
              <TextField
                label="Importe final (€)"
                inputMode="decimal"
                value={total}
                onChange={setTotal}
                placeholder={String(sum / 100)}
                help="Solo si no coincide con el precio de los servicios."
                error={totalBad ? "Escribe un número, por ejemplo 22 o 22,50." : null}
              />
            </Row>
          )}
        </div>
        {old && owner && (
          <Button kind="danger" icon={Ban} className="w-full" onClick={() => setCancelling(true)}>
            Anular esta visita
          </Button>
        )}
      </div>
      <SaveBar>
        {(failed || (tried && totalBad)) && (
          <p role="alert" className="mb-2 text-danger">
            {failed || "Revisa el importe final."}
          </p>
        )}
        <Button className="w-full text-lg" busy={busy} onClick={save}>
          {saved !== null ? "Volver a subir la foto" : services.length ? `${old ? "Guardar cambios" : "Guardar visita"} · ${euro(shown)}` : "Guardar visita"}
        </Button>
        {saved !== null && !busy && (
          <Button kind="plain" className="w-full" onClick={finish}>
            Seguir sin la foto
          </Button>
        )}
      </SaveBar>
      <Sheet open={cancelling} title="Anular visita" onClose={() => setCancelling(false)}>
        <p>Úsalo si se registró por error. Se borran sus notas y su importe. Las fotos se quedan en la ficha, y si venía de una cita, vuelve a quedar pendiente.</p>
        <Button
          kind="danger"
          icon={Ban}
          busy={busy}
          className="mt-5 w-full"
          onClick={async () => {
            setBusy(true);
            try {
              await api("DELETE", `/visits/${old!.id}`);
              toast("Visita anulada");
              changed();
              leave(`/cliente/${id}`);
            } catch (e) {
              toast(message(e), { bad: true });
              setBusy(false);
            }
          }}
        >
          Anular la visita
        </Button>
      </Sheet>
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
