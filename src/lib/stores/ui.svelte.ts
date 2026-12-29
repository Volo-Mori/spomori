import { listen } from "@tauri-apps/api/event";
import type { Track } from "../types";

export interface ToastAction {
  label: string;
  onClick: () => void;
}

export interface ToastItem {
  id: number;
  level: "info" | "warn" | "error";
  message: string;
  action?: ToastAction;
}

export interface ActionSheetContext {
  playlistUri?: string;
  onRemoved?: (track: Track) => void;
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
  actionSheetContext: ActionSheetContext | null;
  addToPlaylistTrack: Track | null;
  toasts: ToastItem[];
}>({
  sidebarCollapsed: false,
  drawer: typeof window !== "undefined" && window.innerWidth >= 768 ? "lyrics" : "closed",
  quickJumpOpen: false,
  importerOpen: false,
  eqOpen: false,
  fixMatchTrack: null,
  actionSheetTrack: null,
  actionSheetContext: null,
  addToPlaylistTrack: null,
  toasts: [],
});

export function pushToast(
  message: string,
  level: "info" | "warn" | "error" = "info",
  action?: ToastAction
) {
  if (!action && ui.toasts.some((t) => t.message === message && t.level === level)) return;
  const id = toastSeq++;
  ui.toasts = [...ui.toasts.slice(-3), { id, level, message, action }];
  setTimeout(() => {
    ui.toasts = ui.toasts.filter((t) => t.id !== id);
  }, action ? 5200 : 4200);
}

export async function initUiEvents() {
  await listen<{ level: "info" | "warn" | "error"; message: string }>("spomori://toast", (e) => {
    pushToast(e.payload.message, e.payload.level);
  });
}
