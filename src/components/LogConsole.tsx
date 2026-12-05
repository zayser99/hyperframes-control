import { useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { ArrowDownToLine, Search, Trash2 } from "lucide-react";
import { clearProjectLogs, MAX_LINES_PER_CHANNEL, type ProjectLogs } from "../hooks/useProcessEvents";
import type { LogLine, ProcessKind } from "../types";

type Channel = "all" | ProcessKind | "errors";

const CHANNELS: { id: Channel; label: string }[] = [
  { id: "all", label: "All" },
  { id: "preview", label: "Preview" },
  { id: "check", label: "Check" },
  { id: "render", label: "Render" },
  { id: "errors", label: "Errors" },
];

const KIND_BADGE: Record<ProcessKind, string> = {
  preview: "text-emerald-400",
  check: "text-sky-400",
  render: "text-violet-400",
};

/** Rendering cap for merged views (each channel is already capped at 2,000 lines). */
const MAX_RENDERED_LINES = 3000;

// The backend strips ANSI already; this is a defensive second pass.
// eslint-disable-next-line no-control-regex
const ANSI_PATTERN = /\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)/g;
const ERROR_PATTERN = /\b(error|failed|fatal|exception)\b|✗/i;

function isErrorLine(line: LogLine): boolean {
  if (line.stream === "stderr") return true;
  return line.stream === "system" && line.text.startsWith("✗");
}

function mergeBySeq(...channels: LogLine[][]): LogLine[] {
  return channels.flat().sort((a, b) => a.seq - b.seq);
}

function formatTime(ts: number): string {
  const date = new Date(ts);
  return date.toLocaleTimeString(undefined, { hour12: false });
}

interface LogConsoleProps {
  projectId: string;
  logs: ProjectLogs;
}

export function LogConsole({ projectId, logs }: LogConsoleProps) {
  const [channel, setChannel] = useState<Channel>("all");
  const [query, setQuery] = useState("");
  const [autoScroll, setAutoScroll] = useState(true);
  const scrollRef = useRef<HTMLDivElement>(null);

  const counts = useMemo(
    () => ({
      all: logs.preview.length + logs.check.length + logs.render.length,
      preview: logs.preview.length,
      check: logs.check.length,
      render: logs.render.length,
      errors: [...logs.preview, ...logs.check, ...logs.render].filter(isErrorLine).length,
    }),
    [logs],
  );

  const visible = useMemo(() => {
    let lines: LogLine[];
    switch (channel) {
      case "all":
        lines = mergeBySeq(logs.preview, logs.check, logs.render);
        break;
      case "errors":
        lines = mergeBySeq(logs.preview, logs.check, logs.render).filter(isErrorLine);
        break;
      default:
        lines = logs[channel];
    }
    const needle = query.trim().toLowerCase();
    if (needle) lines = lines.filter((line) => line.text.toLowerCase().includes(needle));
    return lines.length > MAX_RENDERED_LINES ? lines.slice(lines.length - MAX_RENDERED_LINES) : lines;
  }, [logs, channel, query]);

  useLayoutEffect(() => {
    const el = scrollRef.current;
    if (el && autoScroll) el.scrollTop = el.scrollHeight;
  }, [visible, autoScroll]);

  const onScroll = () => {
    const el = scrollRef.current;
    if (!el) return;
    const atBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
    if (atBottom !== autoScroll) setAutoScroll(atBottom);
  };

  const clear = () => {
    if (channel === "preview" || channel === "check" || channel === "render") {
      clearProjectLogs(projectId, channel);
    } else {
      clearProjectLogs(projectId);
    }
  };

  return (
    <section className="flex min-h-0 flex-1 flex-col">
      <div className="flex items-center gap-2 border-b border-zinc-800/80 px-4 py-1.5">
        <div className="flex items-center gap-0.5">
          {CHANNELS.map(({ id, label }) => (
            <button
              key={id}
              type="button"
              onClick={() => setChannel(id)}
              className={`rounded-md px-2.5 py-1 text-xs transition ${
                channel === id ? "bg-zinc-800 text-zinc-50" : "text-zinc-400 hover:text-zinc-100"
              }`}
            >
              {label}
              {counts[id] > 0 && (
                <span className={`ml-1.5 tabular-nums ${id === "errors" ? "text-red-400" : "text-zinc-500"}`}>
                  {counts[id]}
                </span>
              )}
            </button>
          ))}
        </div>

        <div className="ml-auto flex items-center gap-1">
          <label className="flex items-center gap-1.5 rounded-md border border-zinc-800 bg-zinc-950 px-2 py-1 focus-within:border-zinc-600">
            <Search className="size-3.5 text-zinc-500" />
            <input
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              placeholder="Search logs"
              spellCheck={false}
              className="w-40 bg-transparent text-xs text-zinc-200 outline-none placeholder:text-zinc-600"
            />
          </label>
          <button
            type="button"
            onClick={() => setAutoScroll((value) => !value)}
            title={autoScroll ? "Auto-scroll on" : "Auto-scroll off"}
            className={`rounded-md p-1.5 transition ${
              autoScroll ? "bg-zinc-800 text-emerald-400" : "text-zinc-500 hover:text-zinc-200"
            }`}
          >
            <ArrowDownToLine className="size-3.5" />
          </button>
          <button
            type="button"
            onClick={clear}
            title={channel === "all" || channel === "errors" ? "Clear all logs" : `Clear ${channel} logs`}
            className="rounded-md p-1.5 text-zinc-500 transition hover:bg-zinc-800 hover:text-zinc-200"
          >
            <Trash2 className="size-3.5" />
          </button>
        </div>
      </div>

      <div
        ref={scrollRef}
        onScroll={onScroll}
        className="selectable min-h-0 flex-1 overflow-y-auto bg-zinc-950 px-4 py-2 font-mono text-[12px] leading-[1.55]"
      >
        {visible.length === 0 ? (
          <p className="pt-6 text-center font-sans text-xs text-zinc-600">
            {query ? "No lines match your search." : "No output yet. Start a preview, check or render to see its logs here."}
          </p>
        ) : (
          visible.map((line) => (
            <LogRow key={line.seq} line={line} showKind={channel === "all" || channel === "errors"} query={query} />
          ))
        )}
      </div>

      <footer className="flex items-center justify-between border-t border-zinc-800/80 px-4 py-1 text-[11px] text-zinc-600">
        <span>
          {visible.length} line{visible.length === 1 ? "" : "s"}
          {query && " matching"}
        </span>
        <span>Keeping the last {MAX_LINES_PER_CHANNEL.toLocaleString()} lines per channel</span>
      </footer>
    </section>
  );
}

function LogRow({ line, showKind, query }: { line: LogLine; showKind: boolean; query: string }) {
  const text = line.text.includes("\x1b") ? line.text.replace(ANSI_PATTERN, "") : line.text;
  const tone =
    line.stream === "system"
      ? "text-sky-300/80"
      : ERROR_PATTERN.test(text)
        ? "text-red-400"
        : line.stream === "stderr"
          ? "text-amber-200/80"
          : "text-zinc-300";

  return (
    <div className="flex gap-3 hover:bg-zinc-900/60">
      <span className="shrink-0 text-zinc-600 tabular-nums select-none">{formatTime(line.ts)}</span>
      {showKind && (
        <span className={`w-14 shrink-0 select-none ${KIND_BADGE[line.kind]}`}>{line.kind}</span>
      )}
      <span className={`min-w-0 flex-1 break-all whitespace-pre-wrap ${tone}`}>
        {text ? highlight(text, query) : " "}
      </span>
    </div>
  );
}

function highlight(text: string, query: string): ReactNode {
  const needle = query.trim();
  if (!needle) return text;
  const parts: ReactNode[] = [];
  const lower = text.toLowerCase();
  const target = needle.toLowerCase();
  let index = 0;
  let match = lower.indexOf(target);
  while (match !== -1) {
    if (match > index) parts.push(text.slice(index, match));
    parts.push(
      <mark key={match} className="rounded-sm bg-amber-400/30 text-amber-100">
        {text.slice(match, match + needle.length)}
      </mark>,
    );
    index = match + needle.length;
    match = lower.indexOf(target, index);
  }
  if (index < text.length) parts.push(text.slice(index));
  return parts;
}
