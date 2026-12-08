import { create } from "zustand";
import { createJSONStorage, persist } from "zustand/middleware";

import type { User } from "@/types/job";

interface AuthState {
  user: User | null;
  access: string | null;
  refresh: string | null;
  setSession: (user: User, access: string, refresh: string) => void;
  clearSession: () => void;
  isAuthenticated: () => boolean;
}

// SSR-safe storage: on the server there is no localStorage, and the
// default createJSONStorage(() => localStorage) factory throws, which
// makes the persist middleware skip attaching `api.persist` entirely.
// A no-op Storage on the server keeps `persist` attached everywhere;
// the client always uses the real localStorage.
const ssrSafeStorage = createJSONStorage(() => {
  if (typeof window === "undefined") {
    return {
      getItem: () => null,
      setItem: () => undefined,
      removeItem: () => undefined,
      clear: () => undefined,
      key: () => null,
      length: 0,
    } as Storage;
  }
  return localStorage;
});

export const useAuthStore = create<AuthState>()(
  persist(
    (set, get) => ({
      user: null,
      access: null,
      refresh: null,
      setSession: (user, access, refresh) => set({ user, access, refresh }),
      clearSession: () => set({ user: null, access: null, refresh: null }),
      isAuthenticated: () => get().access !== null,
    }),
    {
      name: "computeforge-auth",
      storage: ssrSafeStorage,
      partialize: (s) => ({ user: s.user, access: s.access, refresh: s.refresh }),
    },
  ),
);
