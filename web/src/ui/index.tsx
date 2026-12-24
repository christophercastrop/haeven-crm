// Todos los controles de la app. Ninguna pantalla define los suyos.
import { Check, ChevronDown, X, type LucideIcon } from "lucide-react";
import { createContext, useCallback, useContext, useEffect, useId, useRef, useState, type ReactNode } from "react";

type Kids = { children: ReactNode };

const KINDS = {
  primary: "bg-gold text-ink font-semibold hover:brightness-110",
  secondary: "border-[1.5px] border-edge bg-raised text-cream hover:border-cream",
  danger: "border-[1.5px] border-danger text-danger hover:bg-danger/10",
  plain: "text-gold underline-offset-4 hover:underline",
};

export function Button({
  kind = "primary",
  icon: Icon,
  busy,
  className = "",
  children,
  ...p
}: { kind?: keyof typeof KINDS; icon?: LucideIcon; busy?: boolean } & React.ButtonHTMLAttributes<HTMLButtonElement>) {
  return (
    <button
      type="button"
      {...p}
      disabled={p.disabled || busy}
      aria-busy={busy || undefined}
      className={`inline-flex min-h-12 items-center justify-center gap-2 rounded-xl px-5 text-base transition disabled:opacity-50 ${KINDS[kind]} ${className}`}
    >
      {Icon && <Icon size={20} aria-hidden />}
      {busy ? "Guardando…" : children}
    </button>
  );
}

export function IconButton({ icon: Icon, label, ...p }: { icon: LucideIcon; label: string } & React.ButtonHTMLAttributes<HTMLButtonElement>) {
  return (
    <button type="button" aria-label={label} title={label} {...p} className="grid size-12 shrink-0 place-items-center rounded-xl text-cream hover:bg-raised disabled:opacity-40">
      <Icon size={22} aria-hidden />
    </button>
  );
}

/** Tarjeta con título grande e icono: separa visualmente cada grupo de datos. */
export function Section({ icon: Icon, title, hint, action, children }: { icon: LucideIcon; title: string; hint?: string; action?: ReactNode } & Kids) {
  const id = useId();
  return (
    <section aria-labelledby={id} className="rounded-2xl border border-line bg-panel p-4">
      <header className="mb-3 flex items-center gap-2.5">
        <Icon size={20} className="shrink-0 text-muted" aria-hidden />
        <h2 id={id} className="min-w-0 flex-1 text-lg font-semibold">
          {title}
          {hint && <span className="ml-2 text-sm font-normal text-muted">{hint}</span>}
        </h2>
        {action}
      </header>
      {children}
    </section>
  );
}

/** Nombre siempre visible encima, ayuda debajo y error diciendo cómo arreglarlo. */
export function Field({
  label,
  required,
  help,
  error,
  children,
}: {
  label: string;
  required?: boolean;
  help?: string;
  error?: string | null;
  children: (a: { id: string; "aria-describedby"?: string; "aria-invalid"?: true; "aria-required"?: true; className: string }) => ReactNode;
}) {
  const id = useId();
  const note = error || help;
  return (
    <div>
      <label htmlFor={id} className="mb-1.5 flex items-baseline justify-between gap-2 text-[15px] font-medium">
        {label}
        {required && <span className="text-sm font-normal text-gold">Obligatorio</span>}
      </label>
      {children({
        id,
        className: `control ${error ? "!border-danger" : ""}`,
        ...(note ? { "aria-describedby": `${id}-n` } : {}),
        ...(error ? { "aria-invalid": true } : {}),
        ...(required ? { "aria-required": true } : {}),
      })}
      {note && (
        <p id={`${id}-n`} className={`mt-1.5 text-sm ${error ? "text-danger" : "text-muted"}`}>
          {note}
        </p>
      )}
    </div>
  );
}

type TextProps = {
  label: string;
  value: string;
  onChange: (v: string) => void;
  required?: boolean;
  help?: string;
  error?: string | null;
  area?: boolean;
} & Omit<React.InputHTMLAttributes<HTMLInputElement>, "onChange" | "value">;

export function TextField({ label, value, onChange, required, help, error, area, ...p }: TextProps) {
  return (
    <Field {...{ label, required, help, error }}>
      {(a) =>
        area ? (
          <textarea {...a} rows={3} maxLength={p.maxLength} placeholder={p.placeholder} value={value} onChange={(e) => onChange(e.target.value)} />
        ) : (
          <input {...p} {...a} value={value} onChange={(e) => onChange(e.target.value)} />
        )
      }
    </Field>
  );
}

export function Select({
  label,
  value,
  onChange,
  options,
  help,
}: {
  label: string;
  value: string;
  onChange: (v: string) => void;
  options: { value: string; label: string }[];
  help?: string;
}) {
  return (
    <Field label={label} help={help}>
      {(a) => (
        <div className="relative">
          <select {...a} className={`${a.className} appearance-none !pr-11`} value={value} onChange={(e) => onChange(e.target.value)}>
            {options.map((o) => (
              <option key={o.value} value={o.value}>
                {o.label}
              </option>
            ))}
          </select>
          <ChevronDown size={20} className="pointer-events-none absolute right-3.5 top-1/2 -translate-y-1/2 text-muted" aria-hidden />
        </div>
      )}
    </Field>
  );
}

const picked = (on: boolean) => (on ? "border-gold bg-gold-soft" : "border-edge bg-ink hover:border-cream");

/** Tarjeta para elegir un servicio. */
export function ChoiceCard({ on, title, detail, onClick }: { on: boolean; title: string; detail: string; onClick: () => void }) {
  return (
    <button
      type="button"
      aria-pressed={on}
      onClick={onClick}
      className={`flex min-h-[4.25rem] items-start gap-2 rounded-xl border-[1.5px] p-3 text-left transition ${picked(on)}`}
    >
      <span className="min-w-0 flex-1">
        <span className="line-clamp-2 font-medium leading-snug [overflow-wrap:anywhere]">{title}</span>
        <span className="mt-0.5 block text-sm text-muted">{detail}</span>
      </span>
      <Tick on={on} />
    </button>
  );
}

function Tick({ on }: { on: boolean }) {
  return (
    <span className={`grid size-5 shrink-0 place-items-center rounded-full border-[1.5px] ${on ? "border-gold bg-gold text-ink" : "border-edge"}`} aria-hidden>
      {on && <Check size={14} strokeWidth={3} />}
    </span>
  );
}

/** Para elegir varias opciones a la vez. */
export function Chip({ on, onClick, children }: { on: boolean; onClick: () => void } & Kids) {
  return (
    <button
      type="button"
      aria-pressed={on}
      onClick={onClick}
      className={`inline-flex min-h-12 max-w-full items-center gap-1.5 rounded-full border-[1.5px] px-4 text-left transition ${picked(on)}`}
    >
      {on && <Check size={16} strokeWidth={3} className="shrink-0 text-gold" aria-hidden />}
      <span className="min-w-0 [overflow-wrap:anywhere]">{children}</span>
    </button>
  );
}

export function Switch({ label, help, on, onChange, disabled }: { label: string; help?: string; on: boolean; onChange: (v: boolean) => void; disabled?: boolean }) {
  const id = useId();
  return (
    <button
      type="button"
      role="switch"
      aria-checked={on}
      aria-labelledby={id}
      aria-describedby={help ? `${id}h` : undefined}
      disabled={disabled}
      onClick={() => onChange(!on)}
      className="flex min-h-14 w-full items-center gap-4 py-2 text-left disabled:opacity-60"
    >
      <span className="min-w-0 flex-1">
        <span id={id} className="block font-medium">
          {label}
        </span>
        {help && (
          <span id={`${id}h`} className="block text-sm text-muted">
            {help}
          </span>
        )}
      </span>
      <span className="text-sm text-muted" aria-hidden>
        {on ? "Sí" : "No"}
      </span>
      <span className={`relative h-8 w-14 shrink-0 rounded-full border-[1.5px] transition ${on ? "border-gold bg-gold" : "border-edge bg-ink"}`} aria-hidden>
        <span className={`absolute top-1 size-5 rounded-full transition-all ${on ? "left-7 bg-ink" : "left-1 bg-muted"}`} />
      </span>
    </button>
  );
}

/** Fila plegada con resumen; al tocarla se abre en el sitio. */
export function Row({ icon: Icon, title, summary, children }: { icon?: LucideIcon; title: string; summary: string } & Kids) {
  const [open, setOpen] = useState(false);
  const id = useId();
  return (
    <div className="border-t border-line first:border-t-0">
      <button type="button" aria-expanded={open} aria-controls={id} onClick={() => setOpen(!open)} className="flex min-h-14 w-full items-center gap-3 px-4 text-left hover:bg-raised">
        {Icon && <Icon size={20} className="shrink-0 text-muted" aria-hidden />}
        <span className="shrink-0 font-medium">{title}</span>
        <span className="min-w-0 flex-1 truncate text-right text-[15px] text-muted">{open ? "" : summary}</span>
        <ChevronDown size={20} className={`shrink-0 text-muted transition ${open ? "rotate-180" : ""}`} aria-hidden />
      </button>
      <div id={id} hidden={!open} className="space-y-4 px-4 pb-5 pt-2">
        {open && children}
      </div>
    </div>
  );
}

export function Sheet({ open, title, onClose, full, children }: { open: boolean; title: string; onClose: () => void; full?: boolean } & Kids) {
  const ref = useRef<HTMLDialogElement>(null);
  const id = useId();
  useEffect(() => {
    const d = ref.current!;
    if (open && !d.open) d.showModal();
    if (!open && d.open) d.close();
  }, [open]);
  return (
    <dialog
      ref={ref}
      aria-labelledby={id}
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
      onClick={(e) => e.target === ref.current && onClose()}
      className={`w-full overflow-y-auto bg-panel p-0 text-cream ${full ? "m-0 h-dvh max-h-none max-w-none" : "m-0 mt-auto max-h-[88dvh] max-w-none rounded-t-3xl border border-line sm:m-auto sm:max-w-lg sm:rounded-3xl"}`}
    >
      {open && (
        <div className="p-5 pb-[max(1.25rem,env(safe-area-inset-bottom))]">
          <header className="mb-3 flex items-center gap-2">
            <h2 id={id} className="flex-1 font-display text-2xl">
              {title}
            </h2>
            <IconButton icon={X} label="Cerrar" onClick={onClose} />
          </header>
          {children}
        </div>
      )}
    </dialog>
  );
}

/** Barra fija con la acción principal de la pantalla. */
export function SaveBar({ children }: Kids) {
  return (
    <div className="sticky bottom-0 z-10 -mx-4 mt-4 border-t border-line bg-ink/95 px-4 pb-[max(0.75rem,env(safe-area-inset-bottom))] pt-3 backdrop-blur lg:mx-0 lg:px-0">
      {children}
    </div>
  );
}

export function Banner({ tone = "info", icon: Icon, children, action }: { tone?: "info" | "danger"; icon: LucideIcon; action?: ReactNode } & Kids) {
  return (
    <div role={tone === "danger" ? "alert" : undefined} className={`flex flex-wrap items-center gap-3 rounded-2xl border p-4 ${tone === "danger" ? "border-danger" : "border-line bg-panel"}`}>
      <Icon size={22} className={`shrink-0 ${tone === "danger" ? "text-danger" : "text-muted"}`} aria-hidden />
      <div className="min-w-[12rem] flex-1">{children}</div>
      {action}
    </div>
  );
}

export function Empty({ icon: Icon, title, children }: { icon: LucideIcon; title: string; children?: ReactNode }) {
  return (
    <div className="grid place-items-center gap-2 rounded-2xl border border-dashed border-line px-6 py-12 text-center">
      <Icon size={32} className="text-muted" aria-hidden />
      <p className="text-lg font-medium">{title}</p>
      <div className="max-w-sm text-muted">{children}</div>
    </div>
  );
}

export const Loading = () => (
  <p role="status" className="py-12 text-center text-muted">
    Cargando…
  </p>
);

// ---- Avisos ----

type Toast = { id: number; text: string; bad?: boolean; undo?: () => void };
const ToastCtx = createContext<(text: string, o?: { bad?: boolean; undo?: () => void }) => void>(() => {});
export const useToast = () => useContext(ToastCtx);
export const UNDO_MS = 6000;

export function Toasts({ children }: Kids) {
  const [list, setList] = useState<Toast[]>([]);
  const n = useRef(0);
  const add = useCallback((text: string, o: { bad?: boolean; undo?: () => void } = {}) => {
    const id = ++n.current;
    setList((l) => [...l.slice(-2), { id, text, ...o }]);
    setTimeout(() => setList((l) => l.filter((t) => t.id !== id)), o.bad ? 9000 : o.undo ? UNDO_MS : 3000);
  }, []);
  return (
    <ToastCtx.Provider value={add}>
      {children}
      <div role="status" className="pointer-events-none fixed inset-x-4 bottom-24 z-50 grid justify-items-center gap-2 lg:bottom-8">
        {list.map((t) => (
          <div key={t.id} className={`flex min-h-12 max-w-md items-center gap-3 rounded-xl border-[1.5px] bg-raised px-4 py-2 shadow-xl ${t.bad ? "border-danger" : "border-ok"}`}>
            {!t.bad && <Check size={20} className="shrink-0 text-ok" aria-hidden />}
            <span>{t.text}</span>
            {t.undo && (
              <button
                type="button"
                className="pointer-events-auto min-h-12 px-2 font-semibold text-gold"
                onClick={() => {
                  t.undo!();
                  setList((l) => l.filter((x) => x.id !== t.id));
                }}
              >
                Deshacer
              </button>
            )}
          </div>
        ))}
      </div>
    </ToastCtx.Provider>
  );
}
