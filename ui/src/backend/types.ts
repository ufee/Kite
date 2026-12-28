/**
 * The only door from the UI to the core. `MockBackend` simulates the core in memory,
 * `TauriBackend` (later stages) calls the Rust commands of the same names.
 */

/** Server id. Everything internal points to the id, never to the code, so renaming keeps all memory. */
export type ServerId = string;
/** A file source: this PC or a server (the user travels next to it). */
export type Src = 'local' | ServerId;

export interface ServerUser {
  name: string;
  /** 'auto' follows the server's key mode; otherwise a key file name from ~/.ssh */
  key: string;
}

export interface Tunnel {
  id: string; name: string; type: 'local'; localHost: '127.0.0.1'; localPort: number;
  remoteHost: string; remotePort: number; autoStart: boolean;
}
export interface TunnelStatus {
  id: string; serverId: ServerId; presetId: string | null; preset: Tunnel;
  agent: 'cli' | 'mcp' | null; state: 'starting' | 'active' | 'error';
  port: number | null; error: string | null; channelError: string | null;
}
export type TunnelMode = 'deny' | 'ask' | 'allow';

export interface Server {
  tunnels?: Tunnel[];
  id: ServerId;
  code: string;
  group: string;
  description: string;
  host: string;
  port: number;
  /** Only null or absent means direct. Never fall back to direct for a broken reference. */
  jumpServerId?: ServerId | null;
  users: ServerUser[];
  defaultUser: string;
  keyMode: 'auto' | 'file';
  keyFile: string;
  /** Password-only server; the password itself lives in the OS keychain. */
  authPass: boolean;
  startDir: string;
  keepalive: number;
}

export interface Entry {
  name: string;
  dir: boolean;
  /** Symbolic link: shown with a mark, `dir` follows the target, a broken link is a file. */
  link?: boolean;
  size: number;
  mtime: number;
  /** rwx string without the type letter on servers, empty locally */
  perm: string;
  owner: string;
  group: string;
  hidden?: boolean;
}

export type ErrCode =
  | 'ENOENT' | 'ENOTDIR' | 'EACCES' | 'EEXIST' | 'EINVAL' | 'BAD_PATH' | 'NO_EXEC'
  | 'TIMEOUT' | 'NET' | 'DROPPED' |'AUTH_KEY' | 'AUTH_PASS' | 'NO_SECRET' | 'AUTH_MULTI' | 'AUTH_METHODS' | 'HOSTKEY_REJECTED' | 'HOSTKEY_CHANGED'
  | 'JUMP' | 'JUMP_ROUTE' | 'ROUTE_CHANGED'
  | 'KEY_FILE' | 'NO_PUBKEY' | 'KEY_CHECK' | 'PASSPHRASE' | 'KEYCHAIN' | 'SSH' | 'CANCELLED' | 'DISCONNECTED'
  | 'SERVER_GONE' | 'BAD_NAME' | 'NAME_CLASH' | 'SOURCE_CHANGED' | 'SERVER_CHANGED' | 'EDIT_WAITS' | 'EDIT_BIG' | 'NOT_REGULAR' | 'DIRECT_FAILED'
  | 'IMPORT_BIG' | 'IMPORT_JSON' | 'IMPORT_VERSION' | 'IMPORT_NO_GROUPS' | 'IMPORT_CODE' | 'IMPORT_HOST' | 'IMPORT_PORT'
  | 'IMPORT_USER' | 'IMPORT_KEY' | 'IMPORT_DUP' | 'IMPORT_JUMP'
  /** The operation arrives in a later stage. */
  | 'NOT_YET';

/** Every failure crossing the boundary. `title` and `text` are ready for the UI. */
export interface BackendError {
  code: ErrCode;
  title: string;
  text: string;
}
export const isBackendError = (e: unknown): e is BackendError =>
  !!e && typeof e === 'object' && 'code' in e && 'title' in e;

export type SessionState = 'wait' | 'live' | 'bad';
/** The shell exited (the tab closes), the connection went away, the server refused the terminal, or a signal killed the shell. */
export type PtyExit = 'exit' | 'disconnected' | 'refused' | 'killed';

export interface HostKeyRequest {
  reqId: number;
  mode: 'tofu' | 'changed';
  server: ServerId;
  code: string;
  host: string;
  port: number;
  /** ED25519, ECDSA, RSA: the server's file to compare with is ssh_host_<lowercase>_key.pub. */
  algo: string;
  fp: string;
  old?: string;
  /** A new host whose address already has a key of another type on record. */
  others: boolean;
}

/** A key file with a passphrase and not in the agent. A wrong phrase rejects the reply; the dialog stays. */
export interface PassphraseRequest {
  reqId: number;
  server: ServerId;
  code: string;
  user: string;
  /** Key file as the user knows it: ~/.ssh/work_ed25519 */
  file: string;
  /** The OpenSSH agent runs: the "add to agent" box is available. */
  agent: boolean;
}

export interface LogRow {
  id: number;
  /** HH:MM:SS.mmm */
  time: string;
  src: string;
  tag: string;
  text: string;
  note: string;
  state: 'run' | 'ok' | 'err';
}

export interface AgentStatus {
  running: boolean;
  keys: string[];
}

/** A newer version on GitHub Releases. */
export interface UpdateInfo {
  version: string;
  /** The release notes, Markdown. */
  notes: string;
  /** This copy installs it itself; a portable copy or a tar.gz gets the release page instead. */
  install: boolean;
}

export interface Endpoint {
  src: Src | 'ext';
  user: string;
  path: string;
}

export type ConflictPolicy = 'replace' | 'both' | 'skip';
export type TransferState = 'wait' | 'count' | 'run' | 'pause' | 'done' | 'err';

export interface TransferItem {
  id: number;
  batch: number;
  name: string;
  /** Target name, differs from `name` with "keep both" */
  tname: string;
  dir: boolean;
  size: number;
  done: number;
  speed: number;
  from: Endpoint;
  to: Endpoint;
  move: boolean;
  state: TransferState;
  err: string;
  /** Lack of rights on the target: the queue offers "as root" */
  denied?: boolean;
  /** The second of two picks that are one name on the target: a retry would land on the first */
  twin?: boolean;
  /** The error's code, for the actions it offers */
  code?: ErrCode;
  /** Server to server, the last run went directly (copied between the servers, not through this PC) */
  direct?: boolean;
  /** The user chose to send it through Kite after a direct run failed */
  relay?: boolean;
}

export interface BatchReport {
  batch: number;
  move: boolean;
  to: Src;
  ok: number;
  bad: number;
  total: number;
}

/** A server of an imported servers.json, checked. An empty group: the file has none. */
export interface ImportServer {
  code: string;
  /** Portable server code; absent keeps the saved route, explicit null selects direct. */
  jumpServer?: string | null;
  desc: string;
  host: string;
  port: number;
  users: ServerUser[];
  defUser: string;
  group: string;
}

/** What AI agents may do with the servers of a group. */
export type AiMode = 'hidden' | 'list' | 'ask' | 'ask30' | 'trusted';
/** Groups not listed are hidden; so is everything while off. */
export interface AiPolicy {
  enabled: boolean;
  /** Off: the asking groups run commands without the dialog. */
  confirm: boolean;
  groups: Record<string, AiMode>;
  tunnels: Record<string, TunnelMode>;
}
/** A request from an AI agent that waits for the person. */
export interface AiAsk {
  id: number;
  kind: 'run' | 'add' | 'update' | 'tunnel';
  route?: string[];
  tunnel?: { local_port: number; remote_host: string; remote_port: number } | null;
  /** What the agent calls itself: a claim, not checked. */
  agent: string;
  client: 'cli' | 'mcp';
  /** The program on the other end of the channel, when the OS tells. */
  exe: string | null;
  server: string;
  group: string;
  host: string;
  port: number;
  user: string;
  command: string;
  /** Bytes of text the command gets on stdin. */
  stdin: number;
  /** The command gets a stream on stdin, its size unknown. */
  stdinStream: boolean;
  /** The group allows "for 30 minutes". */
  allow30: boolean;
  /** `add` or `update` without a question: save and answer, no dialog. */
  auto: boolean;
  /** `add`: the servers, checked by the core. */
  servers: ImportServer[];
  /** `update`: the card, its address before and what changes; `host`, `port`, `user` are the new values. */
  serverId: string;
  oldHost: string;
  oldPort: number;
  changed: ('host' | 'port' | 'user')[];
}
export type AiAnswer = { answer: 'run' } | { answer: 'allow30' } | { answer: 'deny' } | { answer: 'added'; codes: string[] } | { answer: 'updated' };
/** A command running for an agent. */
export interface AiRunning {
  id: number;
  agent: string;
  server: string;
  user: string;
  command: string;
  since: number;
}

export interface TextFile {
  text: string;
  binary: boolean;
  tooBig: boolean;
}

export interface ServerDraft {
  id: ServerId | null;
  code: string;
  host: string;
  port: number;
  jumpServerId?: ServerId | null;
  user: string;
  keyMode: 'auto' | 'file';
  keyFile: string;
  password: string;
  /** The saved server logs in by password: without a new one the core takes the stored password. */
  authPass: boolean;
}

export interface TestResult {
  ok: boolean;
  text: string;
}

export interface Unlisten { (): void }

export interface Backend {
  readonly kind: 'mock' | 'tauri';
  readonly platform: 'windows' | 'linux' | 'macos';

  // SSH
  tunnelList(): Promise<TunnelStatus[]>;
  tunnelStart(server: ServerId, preset: string): Promise<void>;
  tunnelStop(id: string): Promise<void>;
  onTunnels(cb: () => void): Unlisten;
  sshConnect(server: Server, user: string, interactive?: boolean): Promise<void>;
  sshDisconnect(server: ServerId, user?: string): Promise<void>;
  sshTest(draft: ServerDraft): Promise<TestResult>;
  hostkeyRespond(reqId: number, trust: boolean): void;
  /** `phrase` null cancels. Rejects with PASSPHRASE when the phrase does not open the key. */
  passphraseRespond(reqId: number, phrase: string | null, addToAgent: boolean): Promise<void>;
  /** Logs in with a password, installs the selected key and verifies key login. */
  sshInstallKey(draft: ServerDraft): Promise<void>;
  /** Host key state for the card: fingerprint if trusted, null otherwise. */
  hostkeyKnown(host: string, port: number): Promise<string | null>;
  hostkeyForget(host: string, port: number): Promise<void>;
  /** Setting strictHost: off skips the host key check, with a warning in the log. */
  setStrictHost(on: boolean): void;

  // Secrets and keys
  secretSet(server: ServerId, user: string, password: string): Promise<void>;
  secretDelete(server: ServerId, user: string): Promise<void>;
  /** False on Linux without a Secret Service: no password-only servers there. */
  secretsAvailable(): Promise<boolean>;
  agentStatus(): Promise<AgentStatus>;
  keysList(): Promise<string[]>;
  pickKeyFile(): Promise<string | null>;

  // Files
  fsList(src: Src, user: string, path: string): Promise<Entry[]>;
  /** Resolves a typed path; `base` enables relative paths. Rejects with ENOENT, ENOTDIR, EACCES. */
  fsResolve(src: Src, user: string, raw: string, base?: string): Promise<string>;
  fsHome(src: Src, user: string): Promise<string>;
  fsMkdir(src: Src, user: string, path: string): Promise<void>;
  fsRename(src: Src, user: string, from: string, to: string): Promise<void>;
  fsDelete(src: Src, user: string, paths: string[]): Promise<void>;
  fsTrash(paths: string[]): Promise<void>;
  /** `mode` null: only owner or group change. */
  fsChmod(src: Src, user: string, paths: string[], mode: number | null, owner: string, group: string, recursive: boolean): Promise<void>;
  fsReadText(src: Src, user: string, path: string): Promise<TextFile>;
  fsDrives(): Promise<string[]>;

  // Transfers
  transferEnqueue(from: Endpoint, names: Entry[], to: Endpoint, move: boolean, policy: ConflictPolicy): Promise<number>;
  /** Files dropped from a file manager as rows of the folders they came from. Reads `data` before the first await. */
  dropFiles(data: DataTransfer): Promise<{ from: Endpoint; entries: Entry[] }[]>;
  transferPause(id: number): void;
  transferResume(id: number): void;
  transferCancel(id: number): void;
  transferPauseAll(pause: boolean): void;
  transferRetry(id: number, asRoot?: boolean): void;
  transferClearDone(): void;
  transferSetParallel(n: number): void;
  transferKeepTime(keep: boolean): void;
  /** "Copy directly between servers": items started from now on take the direct route. */
  transferDirect(on: boolean): void;
  /** After a failed direct run: these items go through Kite. */
  transferRelay(ids: number[]): void;
  /** Before a server (or one of its users) is disconnected or deleted: its unfinished transfers pause or go. */
  transferDetach(server: ServerId, user: string | undefined, cancel: boolean): Promise<void>;

  // Editing in an external program
  editOpen(src: Src, user: string, path: string, editor: string, autosave: boolean, agreed: boolean): Promise<void>;
  /** Opens the file in an external program to look at: a server file as a read-only copy that is never uploaded. */
  viewOpen(src: Src, user: string, path: string, viewer: string): Promise<void>;
  /** A save goes up; `force` overrides a change on the server the core reported with onEditConflict. */
  editUpload(src: Src, user: string, path: string, force?: boolean): Promise<void>;
  /** The server's version replaces the copy in the editor. */
  editReload(src: Src, user: string, path: string): Promise<void>;
  /** Settings values of the editors installed here; 'system' is always there. */
  editEditors(): Promise<string[]>;
  /** The "upload at once" setting; it holds for the files already open too. */
  editAutosave(on: boolean): void;
  /** Saves made in the editor that are neither on the server nor in the queue: closing loses them. */
  editUnsent(): Promise<{ server: string; name: string }[]>;
  /** The tray icon on or off, its menu in the UI language (Windows). */
  traySet(on: boolean, open: string, autostart: string, quit: string): Promise<void>;
  /** Kite was started at sign-in from the tray's "launch at startup" (Windows). */
  autostarted(): Promise<boolean>;
  /** A newer version on GitHub Releases, or null. Rejects when the check fails (offline, GitHub down). */
  updateCheck(): Promise<UpdateInfo | null>;
  /** Downloads and installs the found version; Kite then restarts as it. Only when `install` was true. */
  updateInstall(onProgress: (done: number, total: number | null) => void): Promise<void>;
  /** The release page of the found version in the browser. */
  updatePage(): Promise<void>;

  // Import and export of the server list
  /** Parses and checks servers.json; rejects with words for the first problem. */
  importRead(text: string): Promise<ImportServer[]>;
  /** Saves the export where the user picks; the path, or null when the dialog was closed. */
  exportWrite(json: string): Promise<string | null>;

  // AI agents (kite-cli): what they may do, their requests and running commands
  aiPolicyGet(): Promise<AiPolicy>;
  aiPolicySet(p: AiPolicy): Promise<void>;
  /** Requests still waiting for the person, oldest first. */
  aiPending(): Promise<AiAsk[]>;
  aiAnswer(id: number, a: AiAnswer): Promise<void>;
  aiRunning(): Promise<AiRunning[]>;
  aiStopAll(): Promise<void>;
  /** Full path of kite-cli next to Kite, or null when it is not there (a dev build). */
  aiCliPath(): Promise<string | null>;

  // Terminal: bytes go through `onData`, not through events
  /** `shell` is the setting (pwsh, powershell, cmd, or a path on Linux); servers run the user's login shell. */
  /** Output is UTF-8 bytes from the core (xterm parses them faster than strings) or text from the mock. */
  /** `onExit` comes after the last output and only for a terminal the UI did not close itself. */
  ptyOpen(src: Src, user: string, cwd: string, shell: string, cols: number, rows: number, onData: (data: string | Uint8Array) => void, onExit: (reason: PtyExit) => void, interactive?: boolean): Promise<number>;
  ptyWrite(id: number, data: string): void;
  ptyResize(id: number, cols: number, rows: number): void;
  /** The terminal is behind on output: the core stops reading until it catches up. */
  ptyPause(id: number, paused: boolean): void;
  ptyClose(id: number): void;
  /** Starts a local shell ahead of the first local tab in `cwd`; that tab takes it with the prompt ready. */
  ptyPrewarm(cwd: string, shell: string): void;

  // State the core already holds (after a UI reload), fetched once after subscribing
  sshSessions(): Promise<{ server: ServerId; user: string; state: SessionState }[]>;
  transferList(): Promise<TransferItem[]>;
  logTail(): Promise<LogRow[]>;

  // Events
  onSshStatus(cb: (server: ServerId, user: string, state: SessionState | null) => void): Unlisten;
  onHostkey(cb: (req: HostKeyRequest) => void): Unlisten;
  onPassphrase(cb: (req: PassphraseRequest) => void): Unlisten;
  /** Host key or passphrase requests nobody will answer any more (server disconnected): close their dialogs. */
  onPromptGone(cb: (reqIds: number[]) => void): Unlisten;
  onTransferState(cb: (items: TransferItem[]) => void): Unlisten;
  onTransferBatch(cb: (r: BatchReport) => void): Unlisten;
  /** A watched file was saved in the editor (`uploaded` false: ask, then editUpload) or its save reached the server. */
  onEditChanged(cb: (src: Src, user: string, path: string, uploaded: boolean) => void): Unlisten;
  /** The server file changed since the copy was taken: the user picks whose version stays. */
  onEditConflict(cb: (src: Src, user: string, path: string) => void): Unlisten;
  /** An autosave could not go up. */
  onEditFailed(cb: (src: Src, user: string, path: string, err: BackendError) => void): Unlisten;
  onLogRow(cb: (row: LogRow) => void): Unlisten;
  onLogUpdate(cb: (row: LogRow) => void): Unlisten;
  onAiAsk(cb: (req: AiAsk) => void): Unlisten;
  /** Requests nobody waits for any more (the agent left, timed out, agents turned off). */
  onAiGone(cb: (ids: number[]) => void): Unlisten;
  onAiRunning(cb: (list: AiRunning[]) => void): Unlisten;
  /** Folder contents changed by the core (transfer finished, move removed a source). */
  onFsChanged(cb: (src: Src, path: string) => void): Unlisten;
  /** Files dropped from a file manager where the page never gets the drop (WebKitGTK): their rows and the point in CSS pixels. */
  onFilesDropped(cb: (groups: { from: Endpoint; entries: Entry[] }[], x: number, y: number) => void): Unlisten;

  // Server list: the core owns the config file, the UI edits a copy and saves it whole
  serversLoad(): Promise<ServerConfig>;
  serversSave(cfg: ServerConfig, rename?: [string, string]): Promise<void>;

  // Files of the app data folder: settings and session are the UI's own JSON, the core only stores them
  stateLoad(doc: StateDoc): Promise<unknown | null>;
  stateSave(doc: StateDoc, data: unknown): Promise<void>;
  /** Terminal history by tab id, ANSI from addon-serialize. */
  termLoad(id: number): Promise<string | null>;
  termSave(id: number, data: string): Promise<void>;
  /** Deletes the history of every tab not in `keep`. */
  termPrune(keep: number[]): Promise<void>;
  /** Opens the history folder in the file manager; false where there is none (a browser tab). */
  termReveal(): Promise<boolean>;
  /** Unfinished transfers from the last run: they come back paused and wait for the user. */
  transferRestore(items: TransferItem[]): void;
  /** Mock only: the demo workspace (live sessions, a running download) on the very first launch. */
  seedDemo?(): void;
}

export type StateDoc = 'settings' | 'session';

export interface ServerConfig {
  servers: Server[];
  /** Group order in the sidebar */
  groups: string[];
}
