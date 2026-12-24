// Piezas compartidas entre la ficha, cerrar visita y las altas.
import { ArrowLeft, Plus, ShieldAlert } from "lucide-react";
import { useState } from "react";
import { api, changed, message } from "../api";
import { go } from "../router";
import { useSession } from "../session";
import type { Client, ConsentKind, Consents, TraitDef, Traits } from "../types";
import { Banner, Button, Chip, IconButton, Row, Select, Switch, TextField, useToast } from "../ui";

export function Header({ title, sub, back, action }: { title: string; sub?: string; back: string; action?: React.ReactNode }) {
  return (
    <header className="flex items-center gap-1 py-3 lg:pt-0">
      <span className="-ml-3 lg:ml-0">
        <IconButton icon={ArrowLeft} label="Volver" onClick={() => go(back)} />
      </span>
      <div className="min-w-0 flex-1">
        <h1 className="line-clamp-2 font-display text-2xl leading-tight [overflow-wrap:anywhere]">{title}</h1>
        {sub && <p className="text-[15px] text-muted">{sub}</p>}
      </div>
      {action}
    </header>
  );
}

export const CONSENTS: { kind: ConsentKind; label: string; help: string; lost: string }[] = [
  { kind: "profile", label: "Guardar sus gustos y notas", help: "Bebida, aficiones y temas de conversación.", lost: "sus preferencias, notas y temas pendientes" },
  { kind: "photos", label: "Hacerle fotos del corte", help: "Solo se ven en esta app.", lost: "todas sus fotos" },
  { kind: "contact", label: "Llamarle o escribirle", help: "Para avisarle cuando le toque corte.", lost: "" },
];

export function ConsentSwitches({ value, onChange }: { value: Consents; onChange: (v: Consents) => void }) {
  return (
    <div className="divide-y divide-line">
      {CONSENTS.map((c) => (
        <Switch key={c.kind} label={c.label} help={c.help} on={value[c.kind]} onChange={(v) => onChange({ ...value, [c.kind]: v })} />
      ))}
    </div>
  );
}

/** Donde falta un permiso, se explica y se puede registrar sin salir de la pantalla. */
export function ConsentGate({ client, kind, children }: { client: Client; kind: ConsentKind; children: React.ReactNode }) {
  const toast = useToast();
  const { owner } = useSession();
  const [busy, setBusy] = useState(false);
  if (client.consents[kind]) return <>{children}</>;
  const c = CONSENTS.find((x) => x.kind === kind)!;
  if (client.withdrawals[kind] && !owner)
    return (
      <Banner icon={ShieldAlert}>El cliente ha retirado este permiso. El responsable tiene que revisarlo.</Banner>
    );
  return (
    <Banner icon={ShieldAlert}>
      <p className="mb-3">Pregúntale antes: «¿Te parece bien que guardemos {kind === "photos" ? "fotos de tu corte" : "tus gustos"} para atenderte mejor?»</p>
      <Button
        kind="secondary"
        busy={busy}
        onClick={async () => {
          setBusy(true);
          try {
            await api("PUT", `/clients/${client.id}/consents/${kind}`, { granted: true });
            toast(`Permiso guardado: ${c.label.toLowerCase()}`);
            changed();
          } catch (e) {
            toast(message(e), { bad: true });
          } finally {
            setBusy(false);
          }
        }}
      >
        Ha dicho que sí
      </Button>
    </Banner>
  );
}

const OTHER = "__otro";

function One({ def, value, onChange, max }: { def: TraitDef; value: string; onChange: (v: string) => void; max: number }) {
  const known = !value || def.options.includes(value);
  const [writing, setWriting] = useState(!known);
  if (!def.options.length) return <TextField label={def.label} value={value} onChange={onChange} maxLength={max} />;
  return (
    <div className="space-y-2">
      <Select
        label={def.label}
        value={writing ? OTHER : value}
        onChange={(v) => {
          setWriting(v === OTHER);
          onChange(v === OTHER ? "" : v);
        }}
        options={[
          { value: "", label: "Sin apuntar" },
          ...def.options.map((o) => ({ value: o, label: o })),
          ...(def.freeText ? [{ value: OTHER, label: "Otro…" }] : []),
        ]}
      />
      {writing && <TextField label={`${def.label}: escribe cuál`} value={value} onChange={onChange} maxLength={max} />}
    </div>
  );
}

function Many({ def, value, onChange, max, bare }: { def: TraitDef; value: string[]; onChange: (v: string[]) => void; max: number; bare?: boolean }) {
  const [text, setText] = useState<string | null>(null);
  const all = [...def.options, ...value.filter((v) => !def.options.includes(v))];
  const add = () => {
    const t = text?.trim();
    if (t && !value.includes(t)) onChange([...value, t]);
    setText(null);
  };
  return (
    <fieldset>
      <legend className={bare ? "sr-only" : "mb-2 text-[15px] font-medium"}>
        {def.label} <span className="font-normal text-muted">· puedes marcar varios</span>
      </legend>
      <div className="flex flex-wrap gap-2">
        {all.map((o) => (
          <Chip key={o} on={value.includes(o)} onClick={() => onChange(value.includes(o) ? value.filter((v) => v !== o) : [...value, o])}>
            {o}
          </Chip>
        ))}
        {def.freeText && text === null && (
          <Button kind="plain" icon={Plus} className="!px-3" onClick={() => setText("")}>
            Otra cosa
          </Button>
        )}
      </div>
      {text !== null && (
        <div className="mt-3 flex items-end gap-2">
          <div className="flex-1">
            <TextField
              label="Escribe cuál"
              autoFocus
              value={text}
              onChange={setText}
              maxLength={max}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  add();
                }
              }}
            />
          </div>
          <Button kind="secondary" onClick={add}>
            Añadir
          </Button>
        </div>
      )}
    </fieldset>
  );
}

/** Lo que más se usa al atender, siempre a la vista. El resto se pliega enseñando su valor. */
const FIRST = ["bebida", "conversacion", "aficiones"];

export function TraitEditor({ value, onChange }: { value: Traits; onChange: (t: Traits) => void }) {
  const { meta } = useSession();
  const editor = (d: TraitDef, bare?: boolean) => {
    const v = value[d.key] ?? [];
    const set = (x: string[]) => onChange({ ...value, [d.key]: x });
    return d.multi ? (
      <Many def={d} value={v} onChange={set} max={meta.traitMaxChars} bare={bare} />
    ) : (
      <One def={d} value={v[0] ?? ""} onChange={(x) => set(x ? [x] : [])} max={meta.traitMaxChars} />
    );
  };
  return (
    <div className="space-y-5">
      {FIRST.flatMap((k) => meta.traits.find((d) => d.key === k) ?? []).map((d) => (
        <div key={d.key}>{editor(d)}</div>
      ))}
      <div className="overflow-hidden rounded-xl border border-line">
        {meta.traits
          .filter((d) => !FIRST.includes(d.key))
          .map((d) => (
            <Row key={d.key} title={d.label} summary={value[d.key]?.join(", ") || "Sin apuntar"}>
              {editor(d, true)}
            </Row>
          ))}
      </div>
    </div>
  );
}

const norm = (v?: string[]) => JSON.stringify(v ?? []);
/** Solo lo que ha cambiado: así no se pisa lo que otra persona guardó mientras tanto. */
export function traitChanges(before: Traits, after: Traits): Traits {
  return Object.fromEntries(Object.entries(after).filter(([k, v]) => norm(v) !== norm(before[k])));
}
