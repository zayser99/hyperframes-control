// Project list state: loading, selection and CRUD actions backed by `storage.rs`.

import { useCallback, useEffect, useMemo, useState } from "react";
import { api, confirmDialog, pickDirectory } from "../services/tauri";
import type { CreateProjectRequest, ProjectView } from "../types";
import { pushToast, toastError } from "./useToasts";

export interface UseProjects {
  projects: ProjectView[];
  activeProject: ProjectView | null;
  loading: boolean;
  selectProject: (id: string) => Promise<void>;
  addProjectFromPicker: () => Promise<void>;
  /** Adds existing project folders (drag & drop) and selects the last one. */
  addProjectPaths: (paths: string[]) => Promise<void>;
  /** Scaffolds a project with `hyperframes init`; throws the backend error on failure. */
  createProject: (request: CreateProjectRequest) => Promise<ProjectView>;
  renameProject: (id: string, name: string) => Promise<boolean>;
  removeProject: (id: string) => Promise<void>;
  revealProject: (id: string) => Promise<void>;
  setProjectPort: (id: string, port: number | null) => Promise<boolean>;
  reload: () => Promise<void>;
}

/** Replaces a project in the list, keeping its position. */
function upsert(list: ProjectView[], project: ProjectView): ProjectView[] {
  const index = list.findIndex((p) => p.id === project.id);
  if (index === -1) return [...list, project];
  const next = list.slice();
  next[index] = project;
  return next;
}

export function useProjects(): UseProjects {
  const [projects, setProjects] = useState<ProjectView[]>([]);
  const [activeId, setActiveId] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  const reload = useCallback(async () => {
    try {
      const [list, settings] = await Promise.all([api.listProjects(), api.getSettings()]);
      setProjects(list);
      setActiveId((current) => {
        const preferred = current ?? settings.activeProjectId;
        if (preferred && list.some((p) => p.id === preferred)) return preferred;
        return list[0]?.id ?? null;
      });
    } catch (error) {
      toastError("Could not load projects", error);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  const selectProject = useCallback(async (id: string) => {
    setActiveId(id);
    try {
      const updated = await api.touchProject(id);
      setProjects((list) => upsert(list, updated));
    } catch (error) {
      toastError("Could not select project", error);
    }
  }, []);

  const createProject = useCallback(async (request: CreateProjectRequest) => {
    const project = await api.createProject(request);
    setProjects((list) => upsert(list, project));
    setActiveId(project.id);
    pushToast("success", `Created ${project.name}`, project.path);
    return project;
  }, []);

  /** Adds existing project folders (picker or drag & drop) and selects the last one. */
  const addProjectPaths = useCallback(async (paths: string[]) => {
    try {
      const added: ProjectView[] = [];
      for (const path of paths) {
        const project = await api.addProject(path);
        added.push(project);
        setProjects((list) => upsert(list, project));
      }
      const last = added[added.length - 1];
      if (!last) return;
      setActiveId(last.id);
      await api.touchProject(last.id);
      if (added.length > 1) {
        pushToast("success", `Added ${added.length} projects`);
      } else if (!last.looksLikeProject) {
        pushToast(
          "info",
          "Folder added",
          "No index.html or hyperframes.json found: this may not be a HyperFrames project.",
        );
      } else {
        pushToast("success", `Added ${last.name}`);
      }
    } catch (error) {
      toastError("Could not add project", error);
    }
  }, []);

  const addProjectFromPicker = useCallback(async () => {
    const path = await pickDirectory("Add HyperFrames project").catch(() => null);
    if (path) await addProjectPaths([path]);
  }, [addProjectPaths]);

  const renameProject = useCallback(async (id: string, name: string) => {
    try {
      const updated = await api.renameProject(id, name);
      setProjects((list) => upsert(list, updated));
      return true;
    } catch (error) {
      toastError("Could not rename project", error);
      return false;
    }
  }, []);

  const removeProject = useCallback(
    async (id: string) => {
      const project = projects.find((p) => p.id === id);
      if (!project) return;
      const confirmed = await confirmDialog(
        `Remove "${project.name}" from the list?\n\nFiles on disk are not deleted.`,
        "Remove project",
        "Remove",
      );
      if (!confirmed) return;
      try {
        await api.removeProject(id);
        const next = projects.filter((p) => p.id !== id);
        setProjects(next);
        setActiveId((current) => (current === id ? (next[0]?.id ?? null) : current));
      } catch (error) {
        toastError("Could not remove project", error);
      }
    },
    [projects],
  );

  const revealProject = useCallback(async (id: string) => {
    try {
      await api.revealProject(id);
    } catch (error) {
      toastError("Could not open folder", error);
    }
  }, []);

  const setProjectPort = useCallback(async (id: string, port: number | null) => {
    try {
      const updated = await api.setProjectPort(id, port);
      setProjects((list) => upsert(list, updated));
      return true;
    } catch (error) {
      toastError("Could not save port", error);
      return false;
    }
  }, []);

  const activeProject = useMemo(
    () => projects.find((p) => p.id === activeId) ?? null,
    [projects, activeId],
  );

  return {
    projects,
    activeProject,
    loading,
    selectProject,
    addProjectFromPicker,
    addProjectPaths,
    createProject,
    renameProject,
    removeProject,
    revealProject,
    setProjectPort,
    reload,
  };
}
