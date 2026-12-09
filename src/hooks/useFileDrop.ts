// Drag & drop onto the window: Tauri reports file-system paths (the webview's own
// HTML5 drag & drop is off), the backend says what each path is.

import { useEffect, useRef, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { api, subscribe } from "../services/tauri";
import type { DroppedItem } from "../types";

/** `null` = nothing is being dragged; `[]` = still inspecting the paths. */
export function useFileDrop(onDrop: (items: DroppedItem[]) => void): DroppedItem[] | null {
  const [hover, setHover] = useState<DroppedItem[] | null>(null);
  const onDropRef = useRef(onDrop);
  onDropRef.current = onDrop;

  useEffect(() => {
    // Every enter / leave / drop starts a new generation: late answers are dropped.
    let generation = 0;
    const inspect = (paths: string[]) => api.inspectPaths(paths).catch((): DroppedItem[] => []);
    return subscribe(() =>
      getCurrentWebview().onDragDropEvent((event) => {
        const payload = event.payload;
        const current = ++generation;
        if (payload.type === "enter") {
          setHover([]);
          void inspect(payload.paths).then((items) => current === generation && setHover(items));
        } else if (payload.type === "leave") {
          setHover(null);
        } else if (payload.type === "drop") {
          setHover(null);
          void inspect(payload.paths).then((items) => onDropRef.current(items));
        } else {
          generation--; // "over" carries no news
        }
      }),
    );
  }, []);

  return hover;
}
