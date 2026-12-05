// Minimal global toast store (no provider needed) built on useSyncExternalStore.

import { useSyncExternalStore } from "react";
import { errorMessage } from "../services/tauri";

export type ToastTone = "info" | "success" | "error";

export interface Toast {
  id: number;
  tone: ToastTone;
  title: string;
  detail?: string;
}

const AUTO_DISMISS_MS: Record<ToastTone, number> = {
  info: 3500,
  success: 3000,
  error: 7000,
};
const MAX_TOASTS = 4;

let toasts: Toast[] = [];
let nextId = 1;
const listeners = new Set<() => void>();

function emit() {
  listeners.forEach((listener) => listener());
}

export function dismissToast(id: number) {
  toasts = toasts.filter((toast) => toast.id !== id);
  emit();
}

export function pushToast(tone: ToastTone, title: string, detail?: string) {
  const id = nextId++;
  toasts = [...toasts, { id, tone, title, detail }].slice(-MAX_TOASTS);
  emit();
  window.setTimeout(() => dismissToast(id), AUTO_DISMISS_MS[tone]);
}

/** Shows an error toast for anything thrown by an IPC call. */
export function toastError(title: string, error: unknown) {
  pushToast("error", title, errorMessage(error));
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function useToasts(): Toast[] {
  return useSyncExternalStore(subscribe, () => toasts);
}
