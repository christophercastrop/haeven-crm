import { CalendarClock, CircleAlert, ShieldCheck, User } from "lucide-react";
import { useState } from "react";
import { api, changed, message, useLoad } from "../api";
import { fullName } from "../format";
import { useUnsaved } from "../router";
import { useSession } from "../session";
import type { Client, ClientView, Consents } from "../types";
import { Banner, Button, Loading, SaveBar, Section, Select, Switch, TextField, useToast } from "../ui";
import { ConsentSwitches, Header } from "./parts";

export type Fields = { firstName: string; lastName: string; phone: string; email: string; notes: string; knownBefore: boolean };
type Errors = Partial<Record<keyof Fields, string>>;
const EMPTY: Fields = { firstName: "", lastName: "", phone: "", email: "", notes: "", knownBefore: false };

export const toFields = (c: Client): Fields => ({
  firstName: c.firstName,
  lastName: c.lastName ?? "",
  phone: c.phone ?? "",
  email: c.email ?? "",
  notes: c.notes ?? "",
  knownBefore: c.knownBefore,
});
export const clientBody = (f: Fields) => f;

/** Mismas reglas que el servidor, para avisar junto al campo. El servidor sigue teniendo la última palabra. */
export function clientErrors(f: Fields): Errors {
  const e: Errors = {};
  if (!f.firstName.trim()) e.firstName = "Escribe el nombre del cliente.";
  const p = f.phone.trim();
  if (p && (!/^[\d +\-().]+$/.test(p) || p.replace(/\D/g, "").length < 6)) e.phone = "Escribe solo números, por ejemplo 600 123 456.";
  if (f.email.trim() && !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(f.email.trim())) e.email = "Falta algo. Ejemplo: nombre@correo.com";
  return e;
}

export function ClientFields({ value, onChange, errors, notes }: { value: Fields; onChange: (f: Fields) => void; errors: Errors; notes?: boolean }) {
  const set = (k: Exclude<keyof Fields, "knownBefore">) => (v: string) => onChange({ ...value, [k]: v });
  return (
    <div className="grid gap-4 sm:grid-cols-2">
      <TextField label="Nombre" required value={value.firstName} onChange={set("firstName")} error={errors.firstName} maxLength={60} autoComplete="off" />
      <TextField label="Apellidos" value={value.lastName} onChange={set("lastName")} maxLength={80} autoComplete="off" help="Como aparece en Treatwell." />
      <TextField label="Teléfono" type="tel" value={value.phone} onChange={set("phone")} error={errors.phone} maxLength={30} autoComplete="off" />
      <TextField label="Email" type="email" value={value.email} onChange={set("email")} error={errors.email} maxLength={120} autoComplete="off" />
      <div className="sm:col-span-2">
        <Switch label="Ya era cliente" help="Venía antes de usar esta app: no saldrá como «Primera vez»." on={value.knownBefore} onChange={(knownBefore) => onChange({ ...value, knownBefore })} />
      </div>
      {notes && (
        <div className="sm:col-span-2">
          <TextField area label="Notas" value={value.notes} onChange={set("notes")} maxLength={500} help="No apuntes temas de salud." />
        </div>
      )}
    </div>
  );
}

const pad = (n: number) => String(n).padStart(2, "0");
function useSlot() {
  const { me, owner } = useSession();
  const [slot, setSlot] = useState(() => {
    const d = new Date(Math.ceil(Date.now() / 3e5) * 3e5);
    return { date: `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`, time: `${pad(d.getHours())}:${pad(d.getMinutes())}`, service: "", barber: String(me.id) };
  });
  const at = new Date(`${slot.date}T${slot.time}`);
  const ok = !Number.isNaN(at.getTime());
  return { slot, setSlot, ok, body: () => ({ startsAt: at.toISOString(), serviceId: slot.service ? Number(slot.service) : null, ...(owner ? { barberId: Number(slot.barber) } : {}) }) };
}

function SlotFields({ s }: { s: ReturnType<typeof useSlot> }) {
  const { meta, owner } = useSession();
  const { slot, setSlot } = s;
  return (
    <Section icon={CalendarClock} title="Cita">
      <div className="grid gap-4 sm:grid-cols-2">
        {owner && <TextField label="Día" required type="date" value={slot.date} onChange={(date) => setSlot({ ...slot, date })} />}
        <TextField label={owner ? "Hora" : "Hora de hoy"} required type="time" value={slot.time} onChange={(time) => setSlot({ ...slot, time })} />
        <div className="sm:col-span-2">
          <Select
            label="Servicio"
            value={slot.service}
            onChange={(service) => setSlot({ ...slot, service })}
            options={[{ value: "", label: "Se decide al llegar" }, ...meta.services.map((x) => ({ value: String(x.id), label: `${x.name} (${x.category})` }))]}
          />
        </div>
        {owner && meta.team.length > 1 && (
          <div className="sm:col-span-2">
            <Select label="¿Quién lo atiende?" value={slot.barber} onChange={(barber) => setSlot({ ...slot, barber })} options={meta.team.map((u) => ({ value: String(u.id), label: u.name }))} />
          </div>
        )}
      </div>
    </Section>
  );
}

export function NewClient({ withAppointment, back }: { withAppointment: boolean; back: string }) {
  const toast = useToast();
  const [f, setF] = useState(EMPTY);
  const [consents, setConsents] = useState<Consents>({ profile: false, photos: false, contact: false });
  const slot = useSlot();
  const [tried, setTried] = useState(false);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState("");
  // Si la ficha se crea y la cita falla, reintentar no crea otra ficha.
  const [created, setCreated] = useState<number | null>(null);
  const leave = useUnsaved(JSON.stringify(f) !== JSON.stringify(EMPTY));
  const errors = clientErrors(f);

  const save = async () => {
    setTried(true);
    if (Object.keys(errors).length) return;
    if (withAppointment && !slot.ok) return setFailed("Elige el día y la hora de la cita.");
    setBusy(true);
    setFailed("");
    try {
      let id = created;
      if (id === null) {
        const { notes: _, ...client } = f;
        id = (await api<{ id: number }>("POST", "/clients", { client, consents })).id;
        setCreated(id);
      }
      if (withAppointment) await api("POST", "/appointments", { clientId: id, ...slot.body() });
      toast(withAppointment ? "Cliente y cita guardados" : "Cliente guardado");
      changed();
      leave(withAppointment ? "/hoy" : `/cliente/${id}`);
    } catch (e) {
      setFailed(message(e));
      setBusy(false);
    }
  };
  return (
    <>
      <Header title="Cliente nuevo" back={back} />
      <div className="space-y-3">
        <div inert={created !== null}>
          <Section icon={User} title="Quién es">
            <ClientFields value={f} onChange={setF} errors={tried ? errors : {}} />
          </Section>
        </div>
        {withAppointment && <SlotFields s={slot} />}
        <div inert={created !== null}>
          <Section icon={ShieldCheck} title="¿Qué permite el cliente?">
            <p className="mb-2 text-muted">Pregúntaselo. Puede cambiar de idea cuando quiera.</p>
            <ConsentSwitches value={consents} onChange={setConsents} />
          </Section>
        </div>
      </div>
      <SaveBar>
        {(failed || (tried && Object.keys(errors).length > 0)) && (
          <p role="alert" className="mb-2 text-danger">
            {failed || "Revisa los campos marcados."}
          </p>
        )}
        <Button className="w-full text-lg" busy={busy} onClick={save}>
          {withAppointment ? "Guardar cliente y cita" : "Guardar cliente"}
        </Button>
      </SaveBar>
    </>
  );
}

export function NewAppointment({ id, back }: { id: number; back: string }) {
  const toast = useToast();
  const { data, error } = useLoad<ClientView>(`/clients/${id}`);
  const slot = useSlot();
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState("");
  const leave = useUnsaved(false);
  const save = async () => {
    if (!slot.ok) return setFailed("Elige el día y la hora.");
    setBusy(true);
    try {
      await api("POST", "/appointments", { clientId: id, ...slot.body() });
      toast("Cita guardada");
      changed();
      leave(back);
    } catch (e) {
      setFailed(message(e));
      setBusy(false);
    }
  };
  return (
    <>
      <Header title={data ? fullName(data.client) : "Cita"} sub="Nueva cita" back={`/cliente/${id}`} />
      {error ? (
        <Banner tone="danger" icon={CircleAlert}>
          {message(error)}
        </Banner>
      ) : !data ? (
        <Loading />
      ) : (
        <SlotFields s={slot} />
      )}
      <p className="mt-3 text-sm text-muted">Esta cita no se crea en Treatwell. Bloquea allí el hueco si hace falta.</p>
      <SaveBar>
        {failed && (
          <p role="alert" className="mb-2 text-danger">
            {failed}
          </p>
        )}
        <Button className="w-full text-lg" busy={busy} disabled={!data} onClick={save}>
          Guardar cita
        </Button>
      </SaveBar>
    </>
  );
}
