import { createContext, useContext } from "react";
import type { Actor, Meta } from "./types";

export const SessionCtx = createContext<{ me: Actor; meta: Meta } | null>(null);
export function useSession() {
  const s = useContext(SessionCtx)!;
  return { ...s, owner: s.me.role === "owner" };
}
