const TZ = "Europe/Madrid";
const fmt = (o: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat("es-ES", { timeZone: TZ, ...o });
const time = fmt({ hour: "2-digit", minute: "2-digit" });
const day = fmt({ day: "numeric", month: "short", year: "numeric" });
const dayTime = fmt({ day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });
// Las fechas sin hora («2026-12-24») se tratan como mediodía UTC para que no salten de día.
const long = new Intl.DateTimeFormat("es-ES", { timeZone: "UTC", weekday: "long", day: "numeric", month: "long" });

export const fTime = (iso: string) => time.format(new Date(iso));
export const fDay = (iso: string) => day.format(new Date(iso));
export const fDayTime = (iso: string) => dayTime.format(new Date(iso));
export const fLong = (d: string) => {
  const s = long.format(new Date(`${d}T12:00:00Z`));
  return s[0]!.toUpperCase() + s.slice(1);
};
export const addDays = (d: string, n: number) => new Date(Date.parse(`${d}T12:00:00Z`) + n * 864e5).toISOString().slice(0, 10);

export const euro = (cents: number) =>
  new Intl.NumberFormat("es-ES", { style: "currency", currency: "EUR", minimumFractionDigits: cents % 100 ? 2 : 0, maximumFractionDigits: 2 }).format(
    cents / 100,
  );
/** «22», «22,5» → 22.5; null si no es un importe. */
export const parseEuro = (s: string) => {
  const t = s.trim().replace(",", ".");
  return /^\d{1,5}(\.\d{1,2})?$/.test(t) ? Number(t) : null;
};

export const fullName = (c: { firstName: string; lastName: string | null }) => [c.firstName, c.lastName].filter(Boolean).join(" ");
export const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;
export const ago = (days: number) => (days <= 0 ? "hoy" : days === 1 ? "ayer" : `hace ${days} días`);

/** «Lados: 1,5 · Degradado: Medio», en el orden en que se apunta. */
export const recipeText = (defs: { key: string; label: string }[], r: Record<string, string>) =>
  defs
    .filter((d) => r[d.key])
    .map((d) => `${d.label}: ${r[d.key]}`)
    .join(" · ");
