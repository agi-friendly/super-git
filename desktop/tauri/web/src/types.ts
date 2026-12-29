// The native session grants only numbered repositories and verified local refs.
// The native host resolves paths. Changes takes only a pinned list request
// or a row and side from that list. No shell commands or Git writes.
interface Repository {
  id: number;
  name: string;
  branch: string | null;
  head: string | null;
  identity: string;
  available: boolean;
  reason: string | null;
}

interface Commit {
  sha: string;
  parents: string[];
  author: string;
  committer: string;
  authored_at: string;
  committed_at: string;
  date: string;
  timestamp: number;
  subject: string;
}

interface Reference {
  name: string;
  kind: string;
  object: string;
  tip: string | null;
  subject: string;
  timestamp: number | null;
  symbolic: string | null;
}

interface ReadRequest {
  repo: number;
  scope: string;
  snapshot: string | null;
  offset: number;
  mode: "page" | "oldest" | "window" | "restore";
}

interface Page {
  repo: number;
  identity: string;
  scope: string;
  snapshot: string;
  branch: string | null;
  head: string | null;
  offset: number;
  total: number | null;
  shallow: boolean;
  lanes: string[] | null;
  commits: Commit[];
  next: number | null;
  next_sha: string | null;
  next_parents: string[] | null;
  refs: Reference[];
}

interface FileStatistic {
  status: string;
  label: string;
  original_label: string | null;
  index: number | null;
  original_index: number | null;
  added: number | null;
  removed: number | null;
}

interface FileStatistics {
  commit: string;
  parent: string | null;
  parent_count: number;
  rows: FileStatistic[];
}

interface SingleFilesReply {
  sha: string;
  parents: string[];
  files: {path: string; status: string}[];
  patch: string | null;
}

interface AppInfo {
  single_files: boolean;
  multi_files: boolean;
  repos: Repository[];
  practice: boolean;
  secondary: boolean;
  check: boolean;
  workspace: WorkspaceSnapshot | null;
  scan_available: boolean;
  direct_finder: boolean;
  direct_main?: boolean;
  direct_check?: boolean;
  sample_changes: boolean;
  sealed_changes?: boolean;
  sealed_restart?: boolean;
  fetch_review: boolean;
  fetch_example: boolean;
  workspace_changes: boolean;
  workspace_candidate?: boolean;
  workspace_writer: boolean;
  stage_trial?: StageTrial | null;
  native_signals: boolean;
  manager_branches?: boolean;
  primary_logs?: boolean;
  primary_large?: boolean;
  patch_export: boolean;
  selected_files: boolean;
  selected_example: boolean;
  file_statistics: boolean;
  bookmarks: boolean;
  worktree_heads: boolean;
}

interface Window {
  readonly sg: {
    info(): Promise<AppInfo>;
    read(generation: number, request: ReadRequest): Promise<Page>;
    cancel(generation: number): Promise<void>;
    organize(revision: number, request: OrganizerRequest): Promise<{ workspace: WorkspaceSnapshot; proposal: CatalogProposal | null; finder?: FinderReview | null; primary?: PrimaryResult | null; direct?: MainResult | null }>;
    dismiss(): Promise<void>;
    remember(offset: number, first: number, pixel: number): Promise<WorkspaceReading>;
    revision(generation: number, request: RevisionRequest): Promise<RevisionReply>;
    singleFiles(request: {offset: number; row: number; counts:boolean}, signal: AbortSignal): Promise<SingleFilesReply>;
    singleReads(): number;
    singleCounts(): number;
    selectedFiles(request: SelectedRequest, signal: AbortSignal): Promise<SelectedReply>;
    closeSelected(): Promise<void>;
    followFiles(request: FollowRequest, signal: AbortSignal): Promise<FollowReply>;
    closeFollow(): Promise<void>;
    followStatsRequests(): number;
    followComparisons(): number;
    followRequests(): number;
    cancelRevision(generation: number): Promise<void>;
    patch(request: PatchRequest): Promise<PatchReply>;
    statisticsRequests(): number;
    statistics(request: { ticket: string; parent: number | null }, signal: AbortSignal): Promise<FileStatistics>;
    closeSealedChanges(): Promise<void>;
    changes(request: ChangesRequest, signal: AbortSignal): Promise<ChangesReply>;
    saveColumns(layout: LogColumnLayout | null): Promise<LogColumnLayout | null>;
    draft(request: DraftRequest): Promise<DraftReply>;
    signals(generation: number, request: SignalRequest): Promise<SignalReply>;
    cancelSignals(generation: number): Promise<void>;
    workHistory(request:WorkHistoryRequest, signal:AbortSignal): Promise<WorkHistoryReply>;
    closeWorkHistory(): Promise<void>;
    writer: WriterBridge;
    preview(request: PreviewRequest, signal: AbortSignal): Promise<PreviewReply>;
    track: TrackingSend;
    branches: BranchesRead;
    closeBranches(): Promise<void>;
    fetchReview: FetchBridge;
    overview(request: OverviewRequest, signal: AbortSignal): Promise<OverviewSummary>;
    combined(request: CombinedRequest, signal: AbortSignal): Promise<CombinedReply>;
    draftPins(request: DraftPinRequest, signal: AbortSignal): Promise<DraftPinReply>;
    bookmarks(request: BookmarkRequest, signal: AbortSignal): Promise<BookmarkReply>;
    links(request: LinkRequest, signal: AbortSignal): Promise<{ reply: LinkReply; workspace: WorkspaceSnapshot | null }>;
    second(): Promise<void>;
    report(data: string): Promise<void>;
  };
}

type OrganizerRequest =
  | {kind: "primary"; action: PrimaryAction}
  | {kind: "mainOnly"; action: MainAction | {kind: "openOnce"}}
  | {kind: "layout"; action: WorkspaceAction}
  | {kind: "pick"; scan: boolean}
  | {kind: "more"; token: string}
  | {kind: "register"; token: string; ids: number[]}
  | {kind: "find"}
  | {kind: "findMore"; token: string}
  | {kind: "reviewDirect"; token: string; id: number}
  | {kind: "verify"}
  | {kind: "rescan"; root: number};
