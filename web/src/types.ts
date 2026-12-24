export type Role = "owner" | "barber";
export type Actor = { id: number; name: string; role: Role };
export type UserName = { id: number; name: string };

export type TraitDef = { key: string; label: string; multi: boolean; options: string[]; freeText: boolean };
export type Traits = Record<string, string[]>;

export type Service = {
  id: number;
  category: string;
  name: string;
  durationMin: number | null;
  priceCents: number;
  sessions: number;
  active: boolean;
  uses: number;
};

export type Meta = {
  traits: TraitDef[];
  traitMaxChars: number;
  paymentMethods: { key: string; label: string }[];
  services: Service[];
  team: UserName[];
};

export type Appointment = {
  id: number;
  startsAt: string;
  status: "booked" | "cancelled" | "done" | "no_show";
  source: "manual" | "treatwell";
  clientId: number | null;
  name: string;
  serviceId: number | null;
  serviceName: string | null;
  durationMin: number | null;
  barberName: string | null;
  isNew: boolean;
};
export type Agenda = { date: string; today: string; appointments: Appointment[] };

export type ConsentKind = "profile" | "photos" | "contact";
export type Consents = Record<ConsentKind, boolean>;

export type Client = {
  id: number;
  firstName: string;
  lastName: string | null;
  phone: string | null;
  email: string | null;
  notes: string | null;
  consents: Consents;
  withdrawals: Consents;
  createdAt: string;
};
export type ClientSummary = {
  id: number;
  firstName: string;
  lastName: string | null;
  phone: string | null;
  lastVisit: string | null;
  visitCount: number;
  pendingWithdrawal: boolean;
};
export type Visit = {
  id: number;
  visitedAt: string;
  barberName: string;
  paymentMethod?: string;
  totalCents?: number;
  cutNotes: string | null;
  nextTopic: string | null;
  services: { id: number; name: string; priceCents?: number }[];
};
export type Photo = { id: number; visitId: number | null; createdAt: string };
export type ClientView = {
  client: Client;
  traits: Traits;
  visits: Visit[];
  photos: Photo[];
  visitCount: number;
  daysSinceLastVisit: number | null;
  avgIntervalDays: number | null;
  openAppointment: { id: number; startsAt: string; serviceId: number | null } | null;
};

export type BackupStatus = {
  ready: boolean;
  folder: string;
  sameDisk: boolean;
  count: number;
  last: string | null;
  error: string | null;
};
export type AuditRow = { at: string; user: string | null; action: string; entity: string; entityId: number | null };
