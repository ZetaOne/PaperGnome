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
  collections?: number[];
}

export interface Collection {
  id: number;
  name: string;
  parent_id: number | null;
  count: number;
}

export interface HiddenFile {
  sha256: string;
  note: string | null;
  paths: string[];
}

/** What the main list shows. */
export type View =
  | { type: "all" }
  | { type: "kind"; kind: Kind }
  | { type: "unfiled" }
  | { type: "collection"; id: number }
  | { type: "folder"; id: number }
  | { type: "hidden" }
  | { type: "focus" };

export const sameView = (a: View, b: View) => JSON.stringify(a) === JSON.stringify(b);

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
  home: string | null;
}

let homeDir: string | null = null;
export const setHome = (h: string | null) => (homeDir = h ? h.replace(/[\\/]+$/, "") : null);
/** "/home/me/Papers/x.pdf" -> "~/Papers/x.pdf" */
export const tildify = (p: string) =>
  homeDir && (p === homeDir || p.startsWith(homeDir + "/") || p.startsWith(homeDir + "\\")) ? "~" + p.slice(homeDir.length) : p;

export type PaperPatch = Partial<Pick<Paper, "kind" | "title" | "rating" | "read_status">>;

export interface Stats {
  papers: number; books: number; items: number; files: number; missing_files: number; folders: number;
  hidden: number; unfiled: number; focus: number;
}

export const platformInfo = () => invoke<PlatformInfo>("platform_info");
export const listFolders = () => invoke<Folder[]>("list_folders");
export const addFolder = (path: string) => invoke<number>("add_folder", { path });
export const removeFolder = (id: number) => invoke<number>("remove_folder", { id });
export const scanFolder = (id: number) => invoke<void>("scan_folder", { id });
export const scanStatus = () => invoke<ScanStatus>("scan_status");
export const stats = () => invoke<Stats>("stats");
export interface PaperQuery {
  q: string; sort: string; limit: number; offset: number;
  folder_id?: number | null; kind?: Kind | null; collection_id?: number | null; unfiled?: boolean; focus?: boolean;
}
export const listPapers = (query: PaperQuery) =>
  invoke<{ total: number; items: Paper[] }>("list_papers", { query });
export const getPaper = (id: number) => invoke<Paper>("get_paper", { id });
export const patchPaper = (id: number, patch: PaperPatch) => invoke<Paper>("patch_paper", { id, patch });
export const importFiles = (paths: string[]) => invoke<number>("import_files", { paths });
export const importBytes = (name: string, bytes: Uint8Array) =>
  invoke<void>("import_bytes", bytes, { headers: { "x-file-name": encodeURIComponent(name) } });
export const listCollections = () => invoke<Collection[]>("list_collections");
export const createCollection = (name: string, parentId: number | null) =>
  invoke<number>("create_collection", { name, parentId });
export const renameCollection = (id: number, name: string) => invoke<void>("rename_collection", { id, name });
export const deleteCollection = (id: number) => invoke<void>("delete_collection", { id });
export const addToCollection = (collectionId: number, paperIds: number[]) =>
  invoke<number>("add_to_collection", { collectionId, paperIds });
export const removeFromCollection = (collectionId: number, paperId: number) =>
  invoke<void>("remove_from_collection", { collectionId, paperId });
export const hidePaper = (id: number) => invoke<number>("hide_paper", { id });
export const listHidden = () => invoke<HiddenFile[]>("list_hidden");
export const unhide = (sha256: string) => invoke<void>("unhide", { sha256 });

// ---- reader, highlights, Focus ----------------------------------------------------------

export type HlColor = "yellow" | "blue" | "red" | "green" | "purple";
export const HL_COLORS: { id: HlColor; label: string; css: string }[] = [
  { id: "yellow", label: "Key finding", css: "rgb(255 214 51)" },
  { id: "blue", label: "Method", css: "rgb(107 174 255)" },
  { id: "red", label: "Question / disagree", css: "rgb(255 115 115)" },
  { id: "green", label: "To cite", css: "rgb(115 217 115)" },
  { id: "purple", label: "Other", css: "rgb(191 140 255)" },
];
export const hlCss = (c: string) => HL_COLORS.find((x) => x.id === c)?.css ?? HL_COLORS[0].css;

export interface Annotation {
  id: number;
  paper_id: number;
  page: number;
  kind: "highlight" | "note";
  color: HlColor;
  /** PDF user-space boxes [x1, y1, x2, y2]. */
  rects: [number, number, number, number][];
  text: string;
  comment: string;
  created_at: string;
  updated_at: string;
}
export type NewAnnotation = Pick<Annotation, "paper_id" | "page" | "kind" | "color" | "rects" | "text" | "comment">;

export interface FocusInfo {
  paper_id: number;
  state: "active" | "archived" | "dismissed" | "none";
  dir: string | null;
  main_note: string | null;
  highlights: number;
  notes: number;
  suggest: boolean;
}

export const readPaperFile = (path: string) => invoke<ArrayBuffer>("read_paper_file", { path });
export const listAnnotations = (paperId: number) => invoke<Annotation[]>("list_annotations", { paperId });
export const addAnnotation = (annotation: NewAnnotation) => invoke<Annotation>("add_annotation", { annotation });
export const updateAnnotation = (id: number, patch: { color?: HlColor; comment?: string }) =>
  invoke<Annotation>("update_annotation", { id, patch });
export const deleteAnnotation = (id: number) => invoke<void>("delete_annotation", { id });
export const focusInfo = (paperId: number) => invoke<FocusInfo>("focus_info", { paperId });
export const makeFocus = (paperId: number) => invoke<FocusInfo>("make_focus", { paperId });
export const setFocusState = (paperId: number, value: "active" | "archived" | "dismissed") =>
  invoke<FocusInfo>("set_focus_state", { paperId, value });
export const syncFocus = (paperId: number) => invoke<void>("sync_focus", { paperId });
export const getFocusRoot = () => invoke<string>("get_focus_root");
export const setFocusRoot = (path: string) => invoke<void>("set_focus_root", { path });

// ---- handwriting & figures ---------------------------------------------------------------

export const getInk = (paperId: number, surface: "pdf" | "notebook") =>
  invoke<{ page: number; strokes: import("$lib/ink").Stroke[] }[]>("get_ink", { paperId, surface });
export const saveInk = (paperId: number, surface: "pdf" | "notebook", page: number, strokes: import("$lib/ink").Stroke[]) =>
  invoke<void>("save_ink", { paperId, surface, page, strokes });
export const deleteNotebookPage = (paperId: number, page: number) => invoke<void>("delete_notebook_page", { paperId, page });
export const saveFigure = (paperId: number, page: number, png: Uint8Array) =>
  invoke<string>("save_figure", png, { headers: { "x-paper-id": String(paperId), "x-page": String(page) } });

// ---- reference tree ------------------------------------------------------------------------

export interface Ref {
  id: number;
  direction: "cited" | "citing";
  position: number;
  openalex_id: string | null;
  doi: string | null;
  title: string | null;
  authors: string[];
  year: number | null;
  venue: string | null;
  is_oa: boolean;
  pdf_url: string | null;
  landing_url: string | null;
  status: "none" | "downloaded" | "failed";
  file_path: string | null;
  library_id: number | null;
}
export interface RefTree {
  fetched_at: string | null;
  openalex_id: string | null;
  doi: string | null;
  citing_total: number;
  cited: Ref[];
  citing: Ref[];
}
export interface RefJob { running: boolean; paper_id: number | null; total: number; done: number; ok: number; failed: number; current: string | null; }

export const listReferences = (paperId: number) => invoke<RefTree>("list_references", { paperId });
export const fetchReferences = (paperId: number) => invoke<RefTree>("fetch_references", { paperId });
export const downloadReferences = (paperId: number, ids: number[]) => invoke<void>("download_references", { paperId, ids });
export const referencesJob = () => invoke<RefJob>("references_job");

// ---- Google Drive -----------------------------------------------------------------------------

export interface DriveSync { running: boolean; folder: string | null; checked: number; downloaded: number; skipped: number; failed: number; current: string | null; error: string | null; finished_at: string | null; }
export interface DriveStatus {
  configured: boolean; built_in_client: boolean; client_id: string;
  signed_in: boolean; email: string; name: string;
  folders: { id: string; name: string; last_sync: string | null; files: number }[];
  sync: DriveSync;
  cache_files: number; cache_bytes: number; cache_keep: number;
}
export const driveStatus = () => invoke<DriveStatus>("drive_status");
export const driveSetClient = (clientId: string, clientSecret: string) => invoke<void>("drive_set_client", { clientId, clientSecret });
export const driveSignIn = () => invoke<string>("drive_sign_in");
export const driveSignOut = () => invoke<void>("drive_sign_out");
export const driveFolders = (parent: string) => invoke<{ id: string; name: string }[]>("drive_folders", { parent });
export const driveAddFolder = (id: string, name: string) => invoke<void>("drive_add_folder", { id, name });
export const driveRemoveFolder = (id: string) => invoke<void>("drive_remove_folder", { id });
export const driveSync = () => invoke<void>("drive_sync");
/** Local path for a library file; Google Drive items are downloaded on demand. */
export const localFile = (path: string) => invoke<string>("local_file", { path });
export const isCloud = (path: string | null | undefined) => !!path && path.startsWith("gdrive:");
/** "gdrive:<id>/<name>" -> Drive id */
export const cloudId = (path: string) => path.slice(7).split("/")[0];
/** Paths as shown to people: "~/Papers/x.pdf", or "Google Drive › x.pdf". */
export const displayPath = (path: string) =>
  isCloud(path) ? `Google Drive › ${path.slice(path.indexOf("/") + 1)}` : tildify(path);

// ---- AI assistants ----------------------------------------------------------------------------

export interface AiTarget { id: "claude_desktop" | "claude_code" | "codex"; name: string; available: boolean; connected: boolean; detail: string; }
export interface AiStatus { targets: AiTarget[]; engines: ("claude" | "codex")[]; command: string; }
export interface AiPlan {
  summary: string;
  collections: { path: string; paper_ids: number[] }[];
  hide: { id: number; reason: string }[];
  updates: { id: number; title?: string | null; authors?: string[] | null; year?: number | null; kind?: string | null }[];
}
export interface PreviewPaper { id: number; title: string; year: number | null; }
export interface AiPreview {
  plan: AiPlan;
  collections: { path: string; exists: boolean; papers: PreviewPaper[] }[];
  hide: [PreviewPaper, string][];
  updates: [PreviewPaper, AiPlan["updates"][number]][];
  unknown_ids: number[];
}
export interface AiJob {
  running: boolean; engine: string; seconds: number; log: string[]; error: string | null; preview: AiPreview | null;
  total: number; progress: number; phase: string; eta_seconds: number | null;
}
export interface OrganizeRequest { engine: "claude" | "codex"; scope: "unfiled" | "all" | "collection"; collection?: string | null; instructions: string; }

export const libraryVersion = () => invoke<number>("library_version");
export const aiStatus = () => invoke<AiStatus>("ai_status");
export const aiConnect = (target: string, on: boolean) => invoke<AiStatus>("ai_connect", { target, on });
export const aiOrganizeStart = (request: OrganizeRequest) => invoke<void>("ai_organize_start", { request });
export const aiOrganizeStatus = () => invoke<AiJob>("ai_organize_status");
export const aiOrganizeCancel = () => invoke<void>("ai_organize_cancel");
export const aiOrganizeClear = () => invoke<void>("ai_organize_clear");
export const aiApplyPlan = (plan: AiPlan) =>
  invoke<{ collections_created: number; filed: number; hidden: number; updated: number }>("ai_apply_plan", { plan });

/** "Parent › Child" labels for every collection. */
export function collectionLabels(cols: Collection[]): Map<number, string> {
  const byId = new Map(cols.map((c) => [c.id, c]));
  const out = new Map<number, string>();
  for (const c of cols) {
    const parts = [c.name];
    let p = c.parent_id;
    while (p != null && byId.has(p)) { const x = byId.get(p)!; parts.unshift(x.name); p = x.parent_id; }
    out.set(c.id, parts.join(" › "));
  }
  return out;
}

export const openPath = (path: string) => invoke<void>("open_path", { path });
export const revealPath = (path: string) => invoke<void>("reveal_path", { path });

/** Tauri rejects with a plain string; normalise to a message. */
export const errMsg = (e: unknown) => (e instanceof Error ? e.message : String(e));
