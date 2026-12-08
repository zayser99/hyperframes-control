// Small form building blocks shared by the modals (Settings, New project).

import type { ReactNode } from "react";
import { FolderSearch } from "lucide-react";

export function Section({ title, action, children }: { title: string; action?: ReactNode; children: ReactNode }) {
  return (
    <section className="space-y-3">
      <div className="flex items-center justify-between">
        <h3 className="text-[11px] font-medium tracking-wider text-zinc-500 uppercase">{title}</h3>
        {action}
      </div>
      {children}
    </section>
  );
}

export function PathField({
  label,
  placeholder,
  value,
  onChange,
  onBrowse,
}: {
  label: string;
  placeholder: string;
  value: string;
  onChange: (value: string) => void;
  onBrowse: () => void;
}) {
  return (
    <label className="block space-y-1">
      <span className="text-xs text-zinc-400">{label}</span>
      <div className="flex gap-2">
        <input
          value={value}
          placeholder={placeholder}
          onChange={(event) => onChange(event.target.value)}
          spellCheck={false}
          className="min-w-0 flex-1 rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-200 outline-none placeholder:font-sans placeholder:text-zinc-600 focus:border-emerald-600"
        />
        <button
          type="button"
          onClick={onBrowse}
          title="Browse…"
          className="rounded-md border border-zinc-800 px-2 text-zinc-400 transition hover:bg-zinc-800 hover:text-zinc-100"
        >
          <FolderSearch className="size-4" />
        </button>
      </div>
    </label>
  );
}

export function Toggle({
  label,
  hint,
  checked,
  onChange,
}: {
  label: string;
  hint?: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
}) {
  return (
    <label className="flex cursor-pointer items-start gap-3">
      <input
        type="checkbox"
        checked={checked}
        onChange={(event) => onChange(event.target.checked)}
        className="mt-0.5 size-4 accent-emerald-500"
      />
      <span>
        <span className="block text-sm text-zinc-200">{label}</span>
        {hint && <span className="block text-xs text-zinc-500">{hint}</span>}
      </span>
    </label>
  );
}
