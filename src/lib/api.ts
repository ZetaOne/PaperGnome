import { invoke } from "@tauri-apps/api/core";

export interface Folder {
  id: number;
  path: string;
  watch: boolean;
  managed: boolean;
  last_scan: string | null;
  file_count: number;
  missing_count: number;
  reachable: boolean;
}

export type Kind = "paper" | "book";

/** Extensions PaperGnome indexes. */
export const FORMATS = ["pdf", "epub", "mobi", "azw", "azw3", "djvu", "djv", "fb2"];

export interface FileRec {
  id: number;
  path: string;
  format: string;
  size: number;
  missing: boolean;
  folder_id: number | null;
}

export interface Paper {
  id: number;
  kind: Kind;
  title: string | null;
  authors: string[];
  year: number | null;
  doi: string | null;
  arxiv_id: string | null;
  venue: string | null;
  abstract: string | null;
  isbn: string | null;
  publisher: string | null;
  pages: number | null;
  rating: number;
  read_status: "unread" | "reading" | "read";
  added_at: string;
  file_count: number;
  file_path: string | null;
  format: string | null;
  missing: boolean;
  files?: FileRec[];
}

export interface ScanStatus {
  running: boolean;
  folder: string | null;
  seen: number;
  added: number;
  updated: number;
  moved: number;
  duplicates: number;
  missing: number;
  errors: string[];
  queued: number;
}

export interface PlatformInfo {
  mobile: boolean;
  os: string;
  library_dir: string;
}

export type PaperPatch = Partial<Pick<Paper, "kind" | "title" | "rating" | "read_status">>;

export interface Stats { papers: number; books: number; items: number; files: number; missing_files: number; folders: number }

export const platformInfo = () => invoke<PlatformInfo>("platform_info");
export const listFolders = () => invoke<Folder[]>("list_folders");
export const addFolder = (path: string) => invoke<number>("add_folder", { path });
export const removeFolder = (id: number) => invoke<number>("remove_folder", { id });
export const scanFolder = (id: number) => invoke<void>("scan_folder", { id });
export const scanStatus = () => invoke<ScanStatus>("scan_status");
export const stats = () => invoke<Stats>("stats");
export const listPapers = (query: { q: string; folder_id: number | null; kind: Kind | null; sort: string; limit: number; offset: number }) =>
  invoke<{ total: number; items: Paper[] }>("list_papers", { query });
export const getPaper = (id: number) => invoke<Paper>("get_paper", { id });
export const patchPaper = (id: number, patch: PaperPatch) => invoke<Paper>("patch_paper", { id, patch });
export const importFiles = (paths: string[]) => invoke<number>("import_files", { paths });
export const importBytes = (name: string, bytes: Uint8Array) =>
  invoke<void>("import_bytes", bytes, { headers: { "x-file-name": encodeURIComponent(name) } });
export const openPath = (path: string) => invoke<void>("open_path", { path });
export const revealPath = (path: string) => invoke<void>("reveal_path", { path });

/** Tauri rejects with a plain string; normalise to a message. */
export const errMsg = (e: unknown) => (e instanceof Error ? e.message : String(e));
