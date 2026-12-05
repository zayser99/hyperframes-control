import { CheckCircle2, Info, X, XCircle } from "lucide-react";
import { dismissToast, useToasts, type ToastTone } from "../hooks/useToasts";

const TONE_STYLES: Record<ToastTone, { icon: typeof Info; className: string }> = {
  info: { icon: Info, className: "text-sky-400" },
  success: { icon: CheckCircle2, className: "text-emerald-400" },
  error: { icon: XCircle, className: "text-red-400" },
};

export function Toaster() {
  const toasts = useToasts();
  return (
    <div className="pointer-events-none fixed right-4 bottom-4 z-50 flex w-80 flex-col gap-2">
      {toasts.map((toast) => {
        const { icon: Icon, className } = TONE_STYLES[toast.tone];
        return (
          <div
            key={toast.id}
            className="pointer-events-auto flex items-start gap-2.5 rounded-lg border border-zinc-800 bg-zinc-900/95 p-3 shadow-xl backdrop-blur"
          >
            <Icon className={`mt-0.5 size-4 shrink-0 ${className}`} />
            <div className="min-w-0 flex-1">
              <p className="text-sm text-zinc-100">{toast.title}</p>
              {toast.detail && (
                <p className="selectable mt-0.5 text-xs break-words text-zinc-400">{toast.detail}</p>
              )}
            </div>
            <button
              type="button"
              onClick={() => dismissToast(toast.id)}
              className="rounded p-0.5 text-zinc-500 hover:text-zinc-200"
            >
              <X className="size-3.5" />
            </button>
          </div>
        );
      })}
    </div>
  );
}
