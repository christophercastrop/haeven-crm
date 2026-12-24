import { Check, Copy, Delete, HardDriveDownload, KeyRound, ListChecks, User } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { api, message, onPc, useLoad } from "../api";
import { plural } from "../format";
import type { Actor, UserName } from "../types";
import { Button, Loading, Section, Sheet, Switch, TextField, useToast } from "../ui";
import { CatalogImport } from "./Settings";

export function Login({ onEnter, notice }: { onEnter: (a: Actor) => void; notice?: string }) {
  const { data } = useLoad<{ users: UserName[] }>("/auth/start");
  const [user, setUser] = useState<UserName | null>(null);
  const [pin, setPin] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const users = data?.users;
  const chosen = user ?? (users?.length === 1 ? users[0]! : null);

  const press = useCallback((k: string) => {
    setError("");
    setPin((p) => (k === "del" ? p.slice(0, -1) : (p + k).slice(0, 6)));
  }, []);
  useEffect(() => {
    if (!chosen) return;
    const f = (e: KeyboardEvent) => {
      if (/^\d$/.test(e.key)) press(e.key);
      if (e.key === "Backspace") press("del");
    };
    addEventListener("keydown", f);
    return () => removeEventListener("keydown", f);
  }, [chosen, press]);
  useEffect(() => {
    if (pin.length !== 6 || !chosen || busy) return;
    setBusy(true);
    api<Actor>("POST", "/auth/login", { userId: chosen.id, pin })
      .then(onEnter, (e) => setError(message(e)))
      .finally(() => {
        setBusy(false);
        setPin("");
      });
    // Solo al completar el PIN.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pin]);

  return (
    <main className="mx-auto flex min-h-dvh max-w-sm flex-col justify-center p-6">
      <h1 className="mb-1 text-center font-display text-4xl text-gold">Haeven</h1>
      <p className="mb-8 text-center text-muted">{notice ?? (chosen ? "Escribe tu PIN" : "¿Quién eres?")}</p>
      {!users ? (
        <Loading />
      ) : !chosen ? (
        <ul className="grid gap-3">
          {users.map((u) => (
            <li key={u.id}>
              <Button kind="secondary" icon={User} className="w-full !justify-start text-lg" onClick={() => setUser(u)}>
                {u.name}
              </Button>
            </li>
          ))}
        </ul>
      ) : (
        <>
          <p className="text-center text-xl font-medium">{chosen.name}</p>
          <div className="my-5 flex justify-center gap-3" role="status" aria-label={`${pin.length} de 6 números`}>
            {[0, 1, 2, 3, 4, 5].map((i) => (
              <span key={i} className={`size-4 rounded-full border-2 ${i < pin.length ? "border-gold bg-gold" : "border-edge"}`} />
            ))}
          </div>
          <p role="alert" className="min-h-6 text-center text-danger">
            {error}
          </p>
          <div className="mt-3 grid grid-cols-3 gap-3">
            {["1", "2", "3", "4", "5", "6", "7", "8", "9", "", "0", "del"].map((k) =>
              k ? (
                <button
                  key={k}
                  type="button"
                  disabled={busy}
                  aria-label={k === "del" ? "Borrar" : k}
                  onClick={() => press(k)}
                  className="grid min-h-16 place-items-center rounded-2xl border-[1.5px] border-edge bg-panel text-2xl hover:border-cream active:bg-raised disabled:opacity-50"
                >
                  {k === "del" ? <Delete size={24} aria-hidden /> : k}
                </button>
              ) : (
                <span key="vacío" />
              ),
            )}
          </div>
          {users.length > 1 && (
            <Button
              kind="plain"
              className="mt-4"
              onClick={() => {
                setUser(null);
                setPin("");
                setError("");
              }}
            >
              No soy {chosen.name}
            </Button>
          )}
        </>
      )}
    </main>
  );
}

const STEPS = ["Tu acceso", "Servicios", "Copias"];

/** PC nuevo o disco cambiado: se empieza desde una copia en vez de desde cero. */
function Recover({ onRecovered }: { onRecovered: () => void }) {
  const toast = useToast();
  const input = useRef<HTMLInputElement>(null);
  const [open, setOpen] = useState(false);
  const [file, setFile] = useState<File | null>(null);
  const [phrase, setPhrase] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const send = async () => {
    if (!file) return setError("Elige el archivo de la copia.");
    if (!phrase.trim()) return setError("Escribe la frase que apuntaste en papel.");
    setBusy(true);
    setError("");
    try {
      const f = new FormData();
      f.append("phrase", phrase);
      f.append("file", file);
      const r = await api<{ clients: number; visits: number }>("POST", "/backup/recover", f);
      toast(`Recuperado: ${plural(r.clients, "cliente", "clientes")} y ${plural(r.visits, "visita", "visitas")}`);
      onRecovered();
    } catch (e) {
      setError(message(e));
      setBusy(false);
    }
  };
  return (
    <>
      <Button kind="secondary" icon={HardDriveDownload} className="mt-4 w-full" onClick={() => setOpen(true)}>
        Ya tengo una copia de seguridad
      </Button>
      <Sheet open={open} title="Recuperar una copia" onClose={() => !busy && setOpen(false)}>
        <div className="space-y-4">
          <p className="text-muted">Elige el archivo más reciente. Se llama «haeven-», la fecha y «.hvbk».</p>
          <Button kind="secondary" className="w-full" disabled={busy} onClick={() => input.current!.click()}>
            {file ? file.name : "Elegir archivo"}
          </Button>
          <input ref={input} type="file" accept=".hvbk" hidden aria-label="Archivo de la copia" onChange={(e) => setFile(e.target.files?.[0] ?? null)} />
          <TextField label="Frase de las copias" required value={phrase} onChange={setPhrase} autoComplete="off" spellCheck={false} help="La que apuntaste en papel, con sus guiones." />
          <p role="alert" className="text-danger">
            {error}
          </p>
          <Button className="w-full" busy={busy} onClick={send}>
            Recuperar
          </Button>
        </div>
      </Sheet>
    </>
  );
}

export function Setup({ onDone, onRecovered }: { onDone: (a: Actor) => void; onRecovered: () => void }) {
  const [step, setStep] = useState(0);
  const [me, setMe] = useState<Actor | null>(null);
  const [name, setName] = useState("");
  const [pin, setPin] = useState("");
  const [again, setAgain] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [phrase, setPhrase] = useState("");
  const [written, setWritten] = useState(false);

  useEffect(() => {
    if (step === 2) api<{ passphrase: string }>("POST", "/backup/passphrase").then((r) => setPhrase(r.passphrase), (e) => setError(message(e)));
  }, [step]);

  const create = async () => {
    if (!name.trim()) return setError("Escribe tu nombre.");
    if (pin !== again) return setError("Los dos PIN no coinciden.");
    setBusy(true);
    try {
      setMe(await api<Actor>("POST", "/auth/setup", { name, pin }));
      setError("");
      setStep(1);
    } catch (e) {
      setError(message(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <main className="mx-auto max-w-lg p-5 pt-10">
      <h1 className="font-display text-3xl">Preparar la app</h1>
      {!onPc ? (
        <p className="mt-4 text-lg text-muted">La primera configuración se hace en el PC de la barbería. Cuando termine, vuelve a abrir esta página en el móvil.</p>
      ) : (
        <>
          <ol className="my-6 flex gap-2">
            {STEPS.map((s, i) => (
              <li key={s} aria-current={i === step ? "step" : undefined} className={`flex-1 border-t-4 pt-2 text-sm ${i <= step ? "border-gold" : "border-line text-muted"}`}>
                {i + 1}. {s}
              </li>
            ))}
          </ol>
          {step === 0 && (
            <Section icon={User} title="Tu acceso de responsable">
              <form
                className="space-y-4"
                onSubmit={(e) => {
                  e.preventDefault();
                  void create();
                }}
              >
                <TextField label="Tu nombre" required value={name} onChange={setName} maxLength={40} autoComplete="off" />
                <TextField label="PIN de 6 números" required type="password" inputMode="numeric" maxLength={6} value={pin} onChange={setPin} autoComplete="new-password" help="Evita números seguidos o repetidos." />
                <TextField label="Repite el PIN" required type="password" inputMode="numeric" maxLength={6} value={again} onChange={setAgain} autoComplete="new-password" />
                <p role="alert" className="text-danger">
                  {error}
                </p>
                <Button type="submit" busy={busy} className="w-full">
                  Continuar
                </Button>
              </form>
            </Section>
          )}
          {step === 0 && (
            <Recover onRecovered={onRecovered} />
          )}
          {step === 1 && (
            <Section icon={ListChecks} title="Servicios y precios">
              <CatalogImport onDone={() => setStep(2)} />
            </Section>
          )}
          {step === 2 && (
            <Section icon={KeyRound} title="Frase de las copias de seguridad">
              <p className="text-muted">Apúntala en papel y guárdala fuera del local. Sin ella, nadie puede recuperar las copias si el PC se rompe.</p>
              <p className="my-4 select-all rounded-xl border-[1.5px] border-gold bg-ink p-4 text-center font-mono text-lg tracking-wide">{phrase || "…"}</p>
              <p role="alert" className="text-danger">
                {error}
              </p>
              {navigator.clipboard && (
                <Button kind="secondary" icon={Copy} className="w-full" onClick={() => navigator.clipboard.writeText(phrase)}>
                  Copiar para imprimir
                </Button>
              )}
              <Switch label="Ya la he apuntado en papel" on={written} onChange={setWritten} />
              <Button icon={Check} className="mt-2 w-full" disabled={!written || !phrase} onClick={() => onDone(me!)}>
                Empezar a usar la app
              </Button>
            </Section>
          )}
        </>
      )}
    </main>
  );
}
