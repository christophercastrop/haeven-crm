import { CircleAlert, FolderOpen, HardDriveDownload, KeyRound, ListChecks, Mail, Monitor, ScrollText, ShieldCheck, Smartphone, Upload, UserPlus, Users } from "lucide-react";
import { useRef, useState } from "react";
import { api, changed, message, onPc, useLoad } from "../api";
import { euro, fDayTime, parseEuro, plural } from "../format";
import type { AuditRow, BackupStatus, Device, Mailbox, Role, Service, ServiceKind } from "../types";
import { Banner, Button, Loading, Section, Select, Sheet, Switch, TextField, useToast } from "../ui";

export function Settings() {
  return (
    <>
      <h1 className="py-3 font-display text-3xl">Ajustes</h1>
      <div className="space-y-4">
        <Backups />
        <Treatwell />
        <Phone />
        <Team />
        <Catalog />
        <Audit />
      </div>
    </>
  );
}

function Treatwell() {
  const { data, reload } = useLoad<{ mailbox: Mailbox | null }>("/mail", 60_000);
  const { busy, run } = useAction();
  const [open, setOpen] = useState(false);
  const [leave, setLeave] = useState(false);
  const [address, setAddress] = useState("");
  const [password, setPassword] = useState("");
  const [error, setError] = useState("");
  const [sending, setSending] = useState(false);
  if (!data) return null;
  const m = data.mailbox;
  const start = () => {
    setAddress(m?.address ?? "");
    setPassword("");
    setError("");
    setOpen(true);
  };
  const connect = async () => {
    setSending(true);
    setError("");
    try {
      await api("POST", "/mail", { address, password });
      setPassword("");
      setOpen(false);
      await reload();
    } catch (e) {
      setError(message(e));
    } finally {
      setSending(false);
    }
  };
  return (
    <Section icon={Mail} title="Correo de Treatwell">
      {m ? (
        <div className="space-y-4">
          {m.error && (
            <Banner tone="danger" icon={CircleAlert}>
              {m.error}
            </Banner>
          )}
          <div>
            <p className="font-medium [overflow-wrap:anywhere]">{m.address}</p>
            <p className="text-muted">{m.lastOk ? `Leído por última vez: ${fDayTime(m.lastOk)}` : "Todavía no se ha leído."}</p>
            <p className="text-muted">{m.lastMail ? `Último correo de Treatwell: ${fDayTime(m.lastMail)}` : "Aún no ha llegado ningún correo de Treatwell."}</p>
          </div>
          <Banner icon={CircleAlert}>De momento la app solo comprueba que los correos llegan. Las citas se siguen apuntando a mano.</Banner>
          {m.rejected > 0 && (
            <p className="text-muted [overflow-wrap:anywhere]">
              {plural(m.rejected, "correo descartado", "correos descartados")} por no llevar la firma de Treatwell. Firmado por: {m.rejectedSigners.map((s) => s || "nadie").join(", ")}.
            </p>
          )}
          {onPc ? (
            <div className="grid gap-3 sm:grid-cols-2">
              <Button
                kind="secondary"
                busy={busy}
                onClick={() =>
                  run(async () => {
                    const r = await api<{ mailbox: Mailbox | null }>("POST", "/mail/check");
                    await reload();
                    if (r.mailbox?.error) throw new Error(r.mailbox.error);
                    return "El correo funciona";
                  })
                }
              >
                Probar ahora
              </Button>
              <Button kind="secondary" onClick={m.error ? start : () => setLeave(true)}>
                {m.error ? "Volver a conectar" : "Desconectar"}
              </Button>
              {m.error && (
                <Button kind="plain" onClick={() => setLeave(true)}>
                  Desconectar
                </Button>
              )}
            </div>
          ) : (
            <p className="text-muted">Se cambia desde el PC de la barbería.</p>
          )}
        </div>
      ) : (
        <>
          <p className="mb-4 text-muted">Conecta una cuenta de Gmail que solo reciba los correos de Treatwell. La app la lee, pero no borra ni cambia nada.</p>
          {onPc ? (
            <Button icon={Mail} className="w-full" onClick={start}>
              Conectar el correo
            </Button>
          ) : (
            <p className="text-muted">Se conecta desde el PC de la barbería.</p>
          )}
        </>
      )}
      <Sheet open={open} title="Conectar el correo" onClose={() => !sending && setOpen(false)}>
        <form
          className="space-y-4"
          onSubmit={(e) => {
            e.preventDefault();
            void connect();
          }}
        >
          <p className="text-muted">Usa una cuenta nueva, no tu Gmail personal: esta contraseña abre el buzón entero.</p>
          <TextField label="Dirección de Gmail" required inputMode="email" value={address} onChange={setAddress} autoComplete="off" spellCheck={false} />
          <TextField
            label="Contraseña de aplicación"
            required
            type="password"
            value={password}
            onChange={setPassword}
            autoComplete="off"
            help="16 letras que da Google en myaccount.google.com/apppasswords. No es la contraseña de la cuenta."
          />
          <p role="alert" className="text-danger">
            {error}
          </p>
          <Button className="w-full" type="submit" busy={sending}>
            Conectar
          </Button>
        </form>
      </Sheet>
      <Sheet open={leave} title="Desconectar el correo" onClose={() => setLeave(false)}>
        <p className="text-muted">La app deja de leer el buzón y borra la contraseña de este PC. Los correos siguen en Gmail.</p>
        <Button className="mt-4 w-full" busy={busy} onClick={async () => (await run(async () => (await api("DELETE", "/mail"), await reload(), "Correo desconectado"))) && setLeave(false)}>
          Desconectar
        </Button>
      </Sheet>
    </Section>
  );
}

function Phone() {
  const { data, reload } = useLoad<Device>("/device");
  const { busy, run } = useAction();
  const [n, setN] = useState(0);
  if (!data) return null;
  const set = (body: object, text: string) => run(async () => (await api("PUT", "/device", body), await reload(), text));
  const link = data.links[n] ?? data.links[0];
  return (
    <>
      <Section icon={Smartphone} title="Usar en el móvil">
        <Switch
          label="Permitir móviles de esta red WiFi"
          help={onPc ? "Cada persona entra con su PIN. No lo actives en un WiFi que usen los clientes." : "Se cambia desde el PC de la barbería."}
          on={data.lan}
          disabled={busy || !onPc}
          onChange={(lan) => set({ lan }, lan ? "Ya se puede entrar desde el móvil" : "Uso desde el móvil apagado")}
        />
        {data.lan &&
          (link ? (
            <div className="mt-3 grid items-center gap-5 sm:grid-cols-[auto_1fr]">
              <svg viewBox={`-4 -4 ${link.size + 8} ${link.size + 8}`} role="img" aria-label={`Código QR de ${link.url}`} shapeRendering="crispEdges" className="mx-auto size-48 rounded-xl bg-white">
                <path d={link.path} fill="#000" />
              </svg>
              <div className="space-y-3">
                <p>Conecta el móvil al WiFi del local y apunta con la cámara. También puedes escribir esta dirección:</p>
                <p className="select-all text-lg font-semibold [overflow-wrap:anywhere]">{link.url}</p>
                {data.links.length > 1 && (
                  <Select label="Si no abre, prueba otra dirección" value={String(n)} onChange={(v) => setN(Number(v))} options={data.links.map((l, i) => ({ value: String(i), label: l.url }))} />
                )}
              </div>
              <details className="rounded-xl border border-line sm:col-span-2">
                <summary className="flex min-h-12 items-center px-4 font-medium">El móvil no conecta</summary>
                <ol className="list-decimal space-y-2 border-t border-line py-3 pl-9 pr-4 text-muted">
                  <li>El móvil tiene que estar en el mismo WiFi que el PC, no con datos ni en la red de invitados.</li>
                  <li>En Windows, abre Configuración, Red e Internet, las propiedades de tu red, y elige «Red privada».</li>
                  <li>El PC tiene que estar encendido y sin suspender.</li>
                  <li>Si antes funcionaba, la dirección puede haber cambiado: vuelve a leer el código.</li>
                </ol>
              </details>
            </div>
          ) : (
            <p className="mt-2 text-muted">Este PC no está conectado a ninguna red.</p>
          ))}
      </Section>
      {data.desktop && (
        <Section icon={Monitor} title="En este PC">
          <div className="divide-y divide-line">
            <Switch
              label="Abrir al encender el PC"
              help="Queda junto al reloj. Hace falta para usar la app desde el móvil."
              on={data.desktop.autostart}
              disabled={busy || !onPc}
              onChange={(autostart) => set({ autostart }, autostart ? "Se abrirá al encender" : "Ya no se abre al encender")}
            />
            <Switch
              label="Avisar 10 minutos antes de cada cita"
              help="El aviso enseña solo la hora y el nombre."
              on={data.desktop.notices}
              disabled={busy || !onPc}
              onChange={(notices) => set({ notices }, notices ? "Avisos activados" : "Avisos apagados")}
            />
          </div>
        </Section>
      )}
    </>
  );
}

function useAction() {
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const run = async (f: () => Promise<string | void>) => {
    setBusy(true);
    try {
      const text = await f();
      if (text) toast(text);
      return true;
    } catch (e) {
      toast(message(e), { bad: true });
      return false;
    } finally {
      setBusy(false);
    }
  };
  return { busy, run };
}

function Backups() {
  const { data: b, reload } = useLoad<BackupStatus>("/backup");
  const { busy, run } = useAction();
  const [phrase, setPhrase] = useState("");
  const [folder, setFolder] = useState<string | null>(null);
  if (!b)
    return (
      <Section icon={HardDriveDownload} title="Copias de seguridad">
        <Loading />
      </Section>
    );
  const old = b.last && Date.now() - Date.parse(b.last) > 3 * 864e5;
  return (
    <Section icon={HardDriveDownload} title="Copias de seguridad">
      <div className="space-y-4">
        {(b.error || !b.ready || old) && (
          <Banner tone="danger" icon={CircleAlert}>
            {b.error ? `La última copia falló. ${b.error}` : !b.ready ? "No se están haciendo copias. Crea la frase para activarlas." : "Hace más de 3 días de la última copia."}
          </Banner>
        )}
        <p>{b.last ? `Última: ${fDayTime(b.last)} · ${plural(b.count, "copia guardada", "copias guardadas")}` : "Todavía no hay ninguna copia."}</p>
        {b.sameDisk && <Banner icon={CircleAlert}>Se guardan en este mismo PC. Si se rompe el disco, se pierden. Elige un USB o una carpeta de la nube.</Banner>}
        <div className="grid gap-3 sm:grid-cols-2">
          <Button disabled={!b.ready} busy={busy} icon={HardDriveDownload} onClick={() => run(async () => (await api("POST", "/backup"), await reload(), "Copia hecha y verificada"))}>
            Hacer copia ahora
          </Button>
          <Button
            kind="secondary"
            icon={ShieldCheck}
            disabled={!b.count || busy}
            onClick={() =>
              run(async () => {
                const r = await api<{ clients: number; visits: number; photos: number; missingPhotos: number }>("POST", "/backup/check");
                if (r.missingPhotos) throw new Error(`Faltan ${r.missingPhotos} fotos en la copia.`);
                return `La copia funciona: ${plural(r.clients, "cliente", "clientes")}, ${plural(r.visits, "visita", "visitas")} y ${plural(r.photos, "foto", "fotos")}`;
              })
            }
          >
            Probar la última copia
          </Button>
          <Button kind="secondary" icon={FolderOpen} onClick={() => setFolder(b.sameDisk ? "" : b.folder)}>
            Cambiar carpeta
          </Button>
          <Button kind="secondary" icon={KeyRound} onClick={() => run(async () => setPhrase((await api<{ passphrase: string }>("POST", "/backup/passphrase")).passphrase))}>
            {b.ready ? "Ver la frase" : "Crear la frase"}
          </Button>
        </div>
      </div>
      <Sheet
        open={!!phrase}
        title="Frase de las copias"
        onClose={() => {
          setPhrase("");
          void reload();
        }}
      >
        <p className="text-muted">Apúntala en papel y guárdala fuera del local. Sin ella no se pueden recuperar las copias.</p>
        <p className="mt-4 select-all rounded-xl border-[1.5px] border-gold bg-ink p-4 text-center font-mono text-lg">{phrase}</p>
      </Sheet>
      <Sheet open={folder !== null} title="Carpeta de las copias" onClose={() => setFolder(null)}>
        <TextField label="Ruta de la carpeta" required value={folder ?? ""} onChange={setFolder} placeholder="E:\Copias" help="La carpeta debe existir. Las copias van cifradas." />
        <Button
          className="mt-4 w-full"
          busy={busy}
          onClick={async () => (await run(async () => (await api("PUT", "/backup/folder", { path: folder }), await reload(), "Carpeta guardada"))) && setFolder(null)}
        >
          Guardar carpeta
        </Button>
      </Sheet>
    </Section>
  );
}

type UserRow = { id: number; name: string; role: Role; active: boolean };

function Team() {
  const { data, reload } = useLoad<UserRow[]>("/users");
  const { busy, run } = useAction();
  const [edit, setEdit] = useState<UserRow | "new" | null>(null);
  const [name, setName] = useState("");
  const [pin, setPin] = useState("");
  const open = (u: UserRow | "new") => {
    setName("");
    setPin("");
    setEdit(u);
  };
  const save = async () => {
    const done = await run(async () => {
      if (edit === "new") await api("POST", "/users", { name, pin });
      else await api("PATCH", `/users/${edit!.id}`, { pin });
      await reload();
      changed();
      return edit === "new" ? "Barbero añadido" : "PIN cambiado";
    });
    if (done) setEdit(null);
  };
  return (
    <Section icon={Users} title="Equipo">
      <p className="mb-2 text-muted">Un barbero solo ve a los clientes de hoy. Al desactivarlo pierde el acceso al instante.</p>
      <ul className="divide-y divide-line">
        {data?.map((u) => (
          <li key={u.id} className="flex items-center gap-2">
            <div className="min-w-0 flex-1">
              {u.role === "owner" ? (
                <p className="py-4 font-medium">
                  {u.name} <span className="font-normal text-muted">· Responsable</span>
                </p>
              ) : (
                <Switch
                  label={u.name}
                  help={u.active ? "Con acceso" : "Sin acceso"}
                  on={u.active}
                  disabled={busy}
                  onChange={(active) => run(async () => (await api("PATCH", `/users/${u.id}`, { active }), await reload(), changed(), active ? "Acceso activado" : "Acceso retirado"))}
                />
              )}
            </div>
            <Button kind="plain" className="!px-3" onClick={() => open(u)} aria-label={`Cambiar el PIN de ${u.name}`}>
              PIN
            </Button>
          </li>
        ))}
      </ul>
      <Button kind="secondary" icon={UserPlus} className="mt-3 w-full" onClick={() => open("new")}>
        Añadir barbero
      </Button>
      <Sheet open={edit !== null} title={edit === "new" ? "Añadir barbero" : `Nuevo PIN de ${edit?.name}`} onClose={() => setEdit(null)}>
        <div className="space-y-4">
          {edit === "new" && <TextField label="Nombre" required value={name} onChange={setName} maxLength={40} autoComplete="off" />}
          <TextField
            label="PIN de 6 números"
            required
            inputMode="numeric"
            maxLength={6}
            value={pin}
            onChange={setPin}
            autoComplete="off"
            help={edit === "new" ? "Díselo en persona." : "Se cerrará la sesión en sus dispositivos."}
          />
          <Button className="w-full" busy={busy} onClick={save}>
            Guardar
          </Button>
        </div>
      </Sheet>
    </Section>
  );
}

export function CatalogImport({ onDone }: { onDone: () => void }) {
  const file = useRef<HTMLInputElement>(null);
  const { busy, run } = useAction();
  const send = (path: string, body?: unknown) =>
    run(async () => {
      const r = await api<{ imported: number }>("POST", path, body);
      onDone();
      return `${plural(r.imported, "servicio guardado", "servicios guardados")}`;
    });
  return (
    <>
      <p className="mb-4 text-muted">Carga el archivo de servicios de la barbería. Los precios se pueden cambiar después en Ajustes.</p>
      <div className="grid gap-3">
        <Button icon={Upload} busy={busy} onClick={() => file.current!.click()}>
          Cargar archivo de servicios
        </Button>
        <Button kind="secondary" disabled={busy} onClick={() => send("/services/example")}>
          Usar servicios de ejemplo
        </Button>
      </div>
      <input
        ref={file}
        type="file"
        accept=".json,application/json"
        hidden
        aria-label="Archivo de servicios"
        onChange={async (e) => {
          const f = e.target.files?.[0];
          e.target.value = "";
          if (!f) return;
          let list: unknown;
          try {
            list = JSON.parse(await f.text());
          } catch {
            return void run(async () => {
              throw new Error("Ese archivo no es un catálogo de servicios.");
            });
          }
          void send("/services/import", list);
        }}
      />
    </>
  );
}

const KINDS: { value: ServiceKind; label: string }[] = [
  { value: "cut", label: "Corte" },
  { value: "beard", label: "Barba" },
  { value: "both", label: "Corte y barba" },
  { value: "other", label: "Otro" },
];

function Catalog() {
  const { data, reload } = useLoad<Service[]>("/services");
  const { busy, run } = useAction();
  const [edit, setEdit] = useState<Service | null>(null);
  const [price, setPrice] = useState("");
  const [kind, setKind] = useState<ServiceKind>("other");
  const [load, setLoad] = useState(false);
  const eur = parseEuro(price);
  const patch = (id: number, body: object, text: string) => run(async () => (await api("PATCH", `/services/${id}`, body), await reload(), changed(), text));
  const groups = [...new Set(data?.map((s) => s.category))];
  return (
    <Section icon={ListChecks} title="Servicios y precios" hint={data ? plural(data.length, "servicio", "servicios") : undefined}>
      <div className="space-y-2">
        {groups.map((g) => (
          <details key={g} className="rounded-xl border border-line">
            <summary className="flex min-h-12 items-center px-4 font-medium">{g}</summary>
            <ul className="divide-y divide-line border-t border-line px-4">
              {data!
                .filter((s) => s.category === g)
                .map((s) => (
                  <li key={s.id} className="flex items-center gap-2">
                    <div className="min-w-0 flex-1">
                      <Switch
                        label={s.name}
                        help={s.active ? "Se ofrece" : "Oculto"}
                        on={s.active}
                        disabled={busy}
                        onChange={(active) => patch(s.id, { active }, active ? "Servicio visible" : "Servicio oculto")}
                      />
                    </div>
                    <Button
                      kind="plain"
                      className="!px-2 tabular-nums"
                      aria-label={`Cambiar ${s.name}, ahora ${euro(s.priceCents)}`}
                      onClick={() => {
                        setPrice(String(s.priceCents / 100).replace(".", ","));
                        setKind(s.kind);
                        setEdit(s);
                      }}
                    >
                      {euro(s.priceCents)}
                    </Button>
                  </li>
                ))}
            </ul>
          </details>
        ))}
      </div>
      <Button kind="secondary" icon={Upload} className="mt-3 w-full" onClick={() => setLoad(true)}>
        Cargar servicios
      </Button>
      <Sheet open={!!edit} title={edit?.name ?? ""} onClose={() => setEdit(null)}>
        <TextField
          label="Precio (€)"
          required
          inputMode="decimal"
          value={price}
          onChange={setPrice}
          error={eur === null ? "Escribe un número, por ejemplo 22 o 22,50." : null}
          help="Las visitas ya guardadas conservan su precio."
        />
        <div className="mt-4">
          <Select label="Tipo de trabajo" value={kind} onChange={(k) => setKind(k as ServiceKind)} options={KINDS} help="Decide qué cuenta como «último corte» y qué se apunta al cerrar." />
        </div>
        <Button className="mt-4 w-full" busy={busy} disabled={eur === null} onClick={async () => (await patch(edit!.id, { priceEur: eur, kind }, "Servicio guardado")) && setEdit(null)}>
          Guardar servicio
        </Button>
      </Sheet>
      <Sheet open={load} title="Cargar servicios" onClose={() => setLoad(false)}>
        <CatalogImport
          onDone={() => {
            setLoad(false);
            changed();
          }}
        />
      </Sheet>
    </Section>
  );
}

const ACTIONS: Record<string, string> = {
  setup: "configuró la app",
  login: "entró",
  login_failed: "PIN incorrecto",
  user_create: "añadió un barbero",
  user_update: "cambió un acceso",
  user_deactivate: "retiró un acceso",
  client_create: "creó una ficha",
  client_view: "vio una ficha",
  client_update: "cambió una ficha",
  client_export: "descargó los datos de un cliente",
  client_delete: "borró un cliente",
  traits_update: "cambió preferencias",
  mail_connect: "conectó el correo de Treatwell",
  mail_disconnect: "desconectó el correo de Treatwell",
  recover: "recuperó una copia de seguridad",
  visit_create: "cerró una visita",
  visit_update: "corrigió una visita",
  visit_delete: "anuló una visita",
  topic_done: "marcó un tema como hablado",
  photo_create: "añadió una foto",
  photo_delete: "borró una foto",
  appointment_create: "añadió una cita",
  appointment_cancelled: "canceló una cita",
  appointment_no_show: "marcó «no vino»",
  appointment_booked: "reabrió una cita",
  services_import: "cargó servicios",
  service_update: "cambió un servicio",
};
const describe = (a: string) =>
  ACTIONS[a] ??
  (a.startsWith("consent_grant") ? "guardó un permiso" : a.startsWith("consent_withdraw_requested") ? "pidió retirar un permiso" : a.startsWith("consent_withdraw") ? "retiró un permiso" : a);

function Audit() {
  const [open, setOpen] = useState(false);
  const { data } = useLoad<AuditRow[]>(open ? "/audit" : null);
  return (
    <Section
      icon={ScrollText}
      title="Registro de actividad"
      action={
        <Button kind="plain" className="!px-2" aria-expanded={open} onClick={() => setOpen(!open)}>
          {open ? "Ocultar" : "Ver"}
        </Button>
      }
    >
      <p className="text-muted">Quién ha visto o cambiado cada ficha.</p>
      {open && (
        <ul className="mt-3 max-h-96 divide-y divide-line overflow-y-auto">
          {data?.map((r, i) => (
            <li key={i} className="flex flex-wrap justify-between gap-x-3 py-2.5">
              <span>
                <strong className="font-medium">{r.user ?? "Alguien"}</strong> · {describe(r.action)}
                {r.entity === "client" && r.entityId && <span className="text-muted"> (n.º {r.entityId})</span>}
              </span>
              <span className="text-sm text-muted">{fDayTime(r.at)}</span>
            </li>
          ))}
        </ul>
      )}
    </Section>
  );
}
