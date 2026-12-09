// Full-window hint while files are dragged over the app.

import { Ban, FileAudio, FileVideo, FolderCheck, FolderInput, FolderPlus, Loader2 } from "lucide-react";
import type { ReactNode } from "react";
import type { DroppedItem } from "../types";

interface Describe {
  icon: ReactNode;
  title: string;
  detail: string;
  usable: boolean;
}

/** What dropping these items will do (mirrors the drop handler in App). */
export function describeDrop(items: DroppedItem[]): Describe {
  const projects = items.filter((item) => item.kind === "project");
  if (projects.length > 0) {
    return {
      icon: <FolderPlus className="size-8" />,
      title: projects.length === 1 ? `Add “${projects[0].name}”` : `Add ${projects.length} projects`,
      detail: "Existing HyperFrames projects go to the sidebar.",
      usable: true,
    };
  }
  const item = items.find((candidate) => candidate.kind !== "other");
  switch (item?.kind) {
    case "emptyFolder":
      return {
        icon: <FolderCheck className="size-8" />,
        title: `Create a project in “${item.name}”`,
        detail: "This empty folder becomes a new HyperFrames project.",
        usable: true,
      };
    case "folder":
      return {
        icon: <FolderInput className="size-8" />,
        title: `Create a project inside “${item.name}”`,
        detail: "The new project folder is created in this folder.",
        usable: true,
      };
    case "video":
      return {
        icon: <FileVideo className="size-8" />,
        title: `Create a project from “${item.name}”`,
        detail: "The video is copied into the project and placed on the timeline.",
        usable: true,
      };
    case "audio":
      return {
        icon: <FileAudio className="size-8" />,
        title: `Create a project from “${item.name}”`,
        detail: "The audio is copied into the project and placed on the timeline.",
        usable: true,
      };
    default:
      return {
        icon: <Ban className="size-8" />,
        title: "Nothing to do with this",
        detail: "Drop a project folder, an empty folder, or a video (MP4, WebM, MOV) or audio file (MP3, WAV, M4A).",
        usable: false,
      };
  }
}

export function DropOverlay({ items }: { items: DroppedItem[] | null }) {
  if (items === null) return null;
  const inspecting = items.length === 0;
  const info = inspecting ? null : describeDrop(items);
  const usable = inspecting || info?.usable;
  return (
    <div className="pointer-events-none fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-8 backdrop-blur-sm">
      <div
        className={`flex w-full max-w-md flex-col items-center gap-3 rounded-2xl border-2 border-dashed px-8 py-10 text-center ${
          usable ? "border-emerald-500/70 text-emerald-300" : "border-zinc-700 text-zinc-500"
        }`}
      >
        {inspecting ? <Loader2 className="size-8 animate-spin" /> : info?.icon}
        <p className={`text-lg font-medium ${usable ? "text-zinc-50" : "text-zinc-300"}`}>
          {inspecting ? "Drop to add" : info?.title}
        </p>
        {info && <p className="text-sm text-zinc-400">{info.detail}</p>}
      </div>
    </div>
  );
}
