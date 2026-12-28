import { listen } from "@tauri-apps/api/event";
import type { Track } from "../types";

export interface ToastItem {
  id: number;
  level: "info" | "warn" | "error";
  message: string;
}

let toastSeq = 1;

export const ui = $state<{
  sidebarCollapsed: boolean;
  drawer: "closed" | "lyrics" | "queue";
  quickJumpOpen: boolean;
  importerOpen: boolean;
  eqOpen: boolean;
  fixMatchTrack: Track | null;
  actionSheetTrack: Track | null;
  toasts: ToastItem[];
}>({
  sidebarCollapsed: false,
  drawer: typeof window !== "undefined" && window.innerWidth >= 768 ? "lyrics" : "closed",
  quickJumpOpen: false,
  importerOpen: false,
  eqOpen: false,
  fixMatchTrack: null,
  actionSheetTrack: null,
  toasts: [],
});

export function pushToast(message: string, level: "info" | "warn" | "error" = "info") {
  if (ui.toasts.some((t) => t.message === message && t.level === level)) return;
  const id = toastSeq++;
  ui.toasts = [...ui.toasts.slice(-3), { id, level, message }];
  setTimeout(() => {
    ui.toasts = ui.toasts.filter((t) => t.id !== id);
  }, 4200);
}

export async function initUiEvents() {
  await listen<{ level: "info" | "warn" | "error"; message: string }>("spomori://toast", (e) => {
    pushToast(e.payload.message, e.payload.level);
  });
}
