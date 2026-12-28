import { invoke } from "@tauri-apps/api/core";
import type { Mode } from "../lib/api";
import type { UpdateState } from "./update";

// The commands of the settings window (app/src-tauri/src/commands.rs).

export type StartView = "tree" | "columns";

export interface AppConfig {
  version: number;
  mode: Mode;
  dataDir: string;
  serverUrl: string | null;
  account: string | null;
  email: string | null;
  startView: StartView;
  /** The Markdown folder of each account, by its slug. */
  markdownDirs: Record<string, string>;
  /** The pipeline unloads the OCR model after this many minutes without work: 1, 5, 15 or 60. */
  modelIdleMinutes: number;
  /** What the setup checklist keeps between two starts. */
  setup: SetupRecord;
  /** Which desktop notifications to show; off by default. */
  notifications: NotificationChoices;
}

/** The switch of the desktop notifications and the choice of each event (config.rs). */
export interface NotificationChoices {
  enabled: boolean;
  sync: boolean;
  ocr: boolean;
  agent: boolean;
  problems: boolean;
}

/** Whether macOS lets Notedown show notifications (notify/deliver.rs Authorization). */
export type Authorization = "unknown" | "allowed" | "denied" | "unavailable";

/** What set_notifications answers: the saved config and the permission. */
export interface NotificationsAnswer {
  config: AppConfig;
  authorization: Authorization;
}

/** What the setup checklist keeps (config.rs SetupRecord). */
export interface SetupRecord {
  /** The address of the Supernote's Browse & Access page. */
  backupUrl: string | null;
  /** The backup folder; cleared once both imports are done. */
  backupDir: string | null;
  /** The device's .snbak file; cleared once both imports are done. */
  snbak: string | null;
  setupShown: boolean;
  /** The first Local mode turned Start at login on once. */
  autostartOffered: boolean;
  /** The journal end when the import was done, by the token key of the account; atMs is when
   * the mark was taken (the Mac's clock, shown only); syncAtMark is the newest device
   * lastSyncMs then (the server's clock): a later sync is the first sync. */
  syncMark: { key: string; seq: number; atMs: number; syncAtMark: number | null } | null;
  /** What the first sync after the mark deleted. */
  syncChecked: SyncCheck | null;
  /** The user saw the deletes of the first sync. */
  syncAcknowledged: boolean;
}

export interface SyncCheck {
  files: number;
  folders: number;
  /** null where digests cannot be checked (a server on another machine). */
  digests: number | null;
  /** The journal had a gap: what the first sync changed is not known. */
  cannotTell: boolean;
}

/** What set_setup_record may change; a field left out stays, null clears it. */
export interface SetupChange {
  backupUrl?: string | null;
  backupDir?: string | null;
  snbak?: string | null;
  syncAcknowledged?: boolean;
}

/** The steps of the setup that run the notedown program. */
export type JobKind = "backup" | "importDryRun" | "import" | "appDataDryRun" | "appData";

/** A progress line of a step: a backup counts files and bytes, an import names its phase
 * (recycling, importing, verifying, and "restarting" while the app's server starts again). */
export interface JobProgress {
  kind: JobKind;
  files: number | null;
  bytes: number | null;
  done: number | null;
  total: number | null;
  phase: string | null;
}

/** A step that printed its result. json is the result (backup.json for a backup, the dry run,
 * the import); when ok is false it also holds the error text as json.error. */
export interface JobResult {
  kind: JobKind;
  ok: boolean;
  json: Record<string, unknown> & { error?: string };
}

/** A step that ended without a result. */
export interface JobFailed {
  kind: JobKind;
  text: string;
}

/** What a backup folder holds. time is backup.json's time (RFC 3339). */
export type BackupFolder =
  | { state: "missing" }
  | { state: "empty" }
  | { state: "resumable"; time: string }
  | { state: "complete"; time: string }
  | { state: "foreign" }
  | { state: "unreadable" };

export const SETUP_JOB_PROGRESS_EVENT = "setup-job-progress";
export const SETUP_JOB_DONE_EVENT = "setup-job-done";
export const SETUP_JOB_FAILED_EVENT = "setup-job-failed";
/** Pause stopped the backup ({kind}); the next step may start. */
export const SETUP_JOB_PAUSED_EVENT = "setup-job-paused";

/** Rust saved a sync mark or the check of the first sync: read the config again. */
export const SETUP_RECORD_EVENT = "setup-record";

/** What the commands that touch the server answer while an import runs. */
export const WAIT_FOR_IMPORT = "Wait until the import is done.";

/** The backup folder of a backup made on `today`: ~/supernote-backup-YYYY-MM-DD (local date). */
export function defaultBackupDir(today: Date): string {
  const two = (n: number) => String(n).padStart(2, "0");
  return `~/supernote-backup-${today.getFullYear()}-${two(today.getMonth() + 1)}-${two(today.getDate())}`;
}

export interface Progress {
  file: string;
  done: number;
  total: number;
}

export interface ModelState {
  installed: boolean;
  sizeBytes: number;
  /** The model folder. */
  folder: string | null;
  /** The names of the four model files in the folder. */
  files: string[];
  pulling: boolean;
  progress: Progress | null;
  problem: string | null;
  /** The model files of Notedown 0.1 are still on disk. */
  oldFiles: boolean;
  /** The bytes of the old model files. */
  oldBytes: number;
}

export const MODEL_PROGRESS_EVENT = "model-progress";
export const MODEL_READY_EVENT = "model-ready";
export const MODEL_FAILED_EVENT = "model-failed";
export const SETTINGS_PAGE_EVENT = "settings-page";
/** A new state of the updater (update.rs). */
export const UPDATE_STATE_EVENT = "update-state";

/** The points of a pen, from down to up. */
export type Stroke = [x: number, y: number][];

/** A written line whose text may be wrong. The page counts from 1. */
export interface HandLine {
  id: string;
  text: string;
  note: string;
  page: number;
  strokes: Stroke[];
}

/** The last look for lines, with the answers that came after it. */
export interface HandLook {
  /** The lines to learn from. */
  good: number;
  /** The lines that wait for an answer. */
  ask: HandLine[];
  leftOut: number;
  /** Pages that wait for the OCR. */
  waiting: number;
  /** Notes that could not be read. */
  unreadable: number;
  landscape: number;
  /** Practice sentences and drawn lines. */
  practice: number;
  /** The letters that the good lines hold too few times. */
  rare: string;
}

/** The steps of the handwriting that take long; one runs at a time (hand.rs HandJob). */
export type HandJob = "pull" | "look" | "learn";

/** The own hand of the account (hand.rs HandState). */
export interface HandState {
  /** The base model is there. */
  base: boolean;
  /** A model of the hand is there, and one from before it. */
  model: boolean;
  before: boolean;
  look: HandLook | null;
  /** A learning runs, also one that the app did not start. */
  learning: boolean;
  /** There is something to delete, for example only a drawn line. */
  stored: boolean;
  /** Why the look cannot be read, and what to do. The model and the delete still work. */
  problem: string | null;
  /** The step that the app runs; value goes from 0 to 1. */
  running: { job: HandJob; value: number } | null;
}

/** How a learning went: the lines it used and the test words that can be read. */
export interface HandLearned {
  used: number;
  readable: number;
  words: number;
}

/** A text in the own hand. A capital letter is 1.0 high. */
export interface HandWritten {
  strokes: Stroke[];
  hardToRead: boolean;
}

/** Why a step ended. done: the step itself went well, only the state could not be read after it. */
export interface HandFailed {
  job: HandJob;
  done: boolean;
  text: string;
}

export const HAND_PROGRESS_EVENT = "hand-progress";
export const HAND_DONE_EVENT = "hand-done";
export const HAND_FAILED_EVENT = "hand-failed";

/** The config after a change, and a sentence when an old login stayed in the Keychain. */
export interface ConfigAnswer {
  config: AppConfig;
  keychain: string | null;
}

/** A data folder on this Mac that holds a server, a pipeline or both. */
export interface ExistingFolder {
  path: string;
  /** The accounts of a server folder, by name. */
  server: { accounts: ExistingAccount[] } | null;
  /** The server a pipeline folder reads from; url is null when pipeline.toml names none. */
  pipeline: { url: string | null } | null;
}

export interface ExistingAccount {
  slug: string;
  email: string;
  /** The device backup is imported. */
  imported: boolean;
}

/** What Create account answers when the account was made but the login after it failed. */
export const ACCOUNT_MADE = "The account is made. Log in with it.";

/** The links to the instructions that open_link opens besides the About links. */
export const SETUP_LINKS = {
  gettingStarted: "https://github.com/jordiboehme/notedown/blob/main/docs/getting-started.md",
  otherMachine:
    "https://github.com/jordiboehme/notedown/blob/main/docs/getting-started.md#the-server-on-another-machine",
  pipelineOnMac: "https://github.com/jordiboehme/notedown/blob/main/docs/getting-started.md#a-pipeline-on-a-mac",
};

export const getConfig = () => invoke<AppConfig>("get_config");
export const setMode = (mode: Mode, dataDir: string | null, serverUrl: string | null) =>
  invoke<ConfigAnswer>("set_mode", { mode, dataDir, serverUrl });
export const setStartView = (startView: StartView) => invoke<AppConfig>("set_start_view", { startView });
/** Saves the notification choices; asks macOS for the permission when the switch goes on. */
export const setNotifications = (choices: NotificationChoices) =>
  invoke<NotificationsAnswer>("set_notifications", { choices });
/** Whether macOS lets Notedown show notifications, without asking. */
export const notificationAuthorization = () => invoke<Authorization>("notification_authorization");
export const startProcesses = () => invoke("start_processes");
export const stopProcesses = () => invoke("stop_processes");
export const processLogs = () => invoke<{ server: string[]; pipeline: string[] }>("process_logs");
export const mcpInfo = () => invoke<{ sidecar: string; dataDir: string }>("mcp_info");
export const openLink = (url: string) => invoke("open_link", { url });
export const getAutostart = () => invoke<boolean>("get_autostart");
export const setAutostart = (on: boolean) => invoke<boolean>("set_autostart", { on });
/** Logs in and keeps a write token in the Keychain; answers the config with the account. */
export const logIn = (email: string, password: string) => invoke<ConfigAnswer>("log_in", { email, password });
/** Whether the Keychain keeps a login for the account in the config. */
export const hasLogin = () => invoke<boolean>("has_login");
/** Deletes the login, forgets the account and asks the server to revoke the token (best
 * effort); answers the config without the account. */
export const logOut = () => invoke<AppConfig>("log_out");
/** Makes an account on this Mac's server, then logs in with it; answers the config with the
 * account. */
export const createAccount = (slug: string, email: string, password: string) =>
  invoke<ConfigAnswer>("create_account", { slug, email, password });
/** Connects this Mac's pipeline to the server on another machine with the config's e-mail. */
export const connectPipeline = (password: string) => invoke<ConfigAnswer>("connect_pipeline", { password });
/** What the config's data folder, ~/notedown-data and ~/notedown-mac hold. */
export const existingDetails = () => invoke<ExistingFolder[]>("existing_details");
/** The home folder of this Mac's user; null when the app has none. */
export const homeDir = () => invoke<string | null>("home_dir");
/** Polls the server and the pipeline now; the new status comes as an event. */
export const recheck = () => invoke<void>("recheck");
export const modelState = () => invoke<ModelState>("model_state");
export const modelPull = () => invoke("model_pull");
export const modelPause = () => invoke<ModelState>("model_pause");
export const modelRemove = () => invoke<ModelState>("model_remove");
/** One model file's licence, its model and the page of that model. */
export type LicenceFile = { model: string; page: string; licence: string; licensor: string };

/** The licences of the model files, one per file. Downloads nothing. */
export const modelLicences = () => invoke<LicenceFile[]>("model_licences");
/** Deletes the model files of Notedown 0.1. */
export const modelCleanOld = () => invoke<ModelState>("model_clean_old");
/** Ends the OCR pause; the pause itself starts in the menu bar or the panel. */
export const ocrResume = () => invoke<void>("ocr_resume");
/** Backs the Supernote at url up into dir; progress and the end come as events. */
export const backupStart = (url: string, dir: string, resume: boolean) =>
  invoke<void>("backup_start", { url, dir, resume });
/** Stops the running backup; Resume continues it once setup-job-paused came. */
export const backupPause = () => invoke<void>("backup_pause");
export const backupFolder = (dir: string) => invoke<BackupFolder>("backup_folder", { dir });
/** The dry run of the import of setup.backupDir. */
export const importDryRun = (replace: boolean, allowEmpty: boolean) =>
  invoke<void>("import_dry_run", { replace, allowEmpty });
/** Imports setup.backupDir with the app's server stopped. */
export const importRun = (replace: boolean, allowEmpty: boolean) =>
  invoke<void>("import_run", { replace, allowEmpty });
/** The dry run of the app data import of setup.snbak, or of nothing with empty. */
export const appDataDryRun = (empty: boolean, replace: boolean) =>
  invoke<void>("app_data_dry_run", { empty, replace });
/** Imports the app data with the app's server stopped. */
export const appDataRun = (empty: boolean, replace: boolean) => invoke<void>("app_data_run", { empty, replace });
/** The step that runs, if any. */
export const jobState = () => invoke<JobKind | null>("job_state");
export const setSetupRecord = (change: SetupChange) => invoke<AppConfig>("set_setup_record", { change });
/** The check of the first sync of the login and whether its deletes were seen. */
export const syncState = () => invoke<{ checked: SyncCheck | null; acknowledged: boolean }>("sync_state");
/** Opens the library window at the recycle bin. */
export const openRecycleBin = () => invoke<void>("open_recycle_bin");
/** When a .snbak file was last written, in ms since 1970. */
export const snbakTime = (path: string) => invoke<number>("snbak_time", { path });
/** The Markdown folder of the logged-in account; null without an account. */
export const markdownDir = () => invoke<string | null>("markdown_dir");
/** Saves the Markdown folder of the logged-in account; the pipeline starts again with it. */
export const setMarkdownDir = (dir: string) => invoke<string | null>("set_markdown_dir", { dir });
export const setModelIdle = (minutes: number) => invoke<AppConfig>("set_model_idle", { minutes });
/** Opens the Markdown folder in the Finder (it is made first when it is not there yet). */
export const showMarkdownDir = () => invoke("show_markdown_dir");

export const handStatus = () => invoke<HandState>("hand_status");
/** Start a step; its progress and its end come as events. */
export const handPull = () => invoke<void>("hand_pull");
export const handLook = () => invoke<void>("hand_look");
export const handLearn = () => invoke<void>("hand_learn");
/** Ends the running step without an event. */
export const handStop = () => invoke<HandState>("hand_stop");
/** Keeps the right text of a line or leaves it out; only the id takes the answer back. */
export const handAnswer = (answer: { id: string; text?: string; leaveOut?: true }) =>
  invoke<void>("hand_answer", answer);
/** Sentences to copy by hand, for the letters that are still rare. Reads all notes. */
export const handPractice = (count: number) =>
  invoke<{ sentences: string[]; rare: string }>("hand_practice", { count });
/** Adds a line that was written here: exactly the text, in CSS pixels of one scale. */
export const handDraw = (text: string, strokes: Stroke[]) => invoke<void>("hand_draw", { text, strokes });
/** Writes a text in the own hand. Another seed writes it another way. */
export const handWrite = (text: string, seed: number) => invoke<HandWritten>("hand_write", { text, seed });
/** Uses the model before the last learning again. */
export const handSwap = () => invoke<HandState>("hand_swap");
/** Deletes the answers, the drawn lines and the models of the account. */
export const handDelete = () => invoke<HandState>("hand_delete");
/** Asks where to save the model; answers the path, or null for Cancel. */
export const handExport = () => invoke<string | null>("hand_export");

/** What the updater knows now. */
export const updateState = () => invoke<UpdateState>("update_state");
/** Checks GitHub for a newer version now; the state follows as update-state. */
export const checkForUpdate = () => invoke<{ version: string; notes: string | null } | null>("check_for_update");
/** Installs the update found last and starts Notedown again; the server stops first. */
export const installUpdateAndRestart = () => invoke<void>("install_update_and_restart");

/** The text of a failed command: Rust sends a string. */
export function failure(error: unknown): string {
  return typeof error === "string" ? error : error instanceof Error ? error.message : String(error);
}
