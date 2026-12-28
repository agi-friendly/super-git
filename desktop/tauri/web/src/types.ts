// The native session grants only numbered repositories and verified local refs.
// No paths, shell commands or status/write operations cross this boundary.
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
  mode: "page" | "oldest" | "window";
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

interface AppInfo {
  repos: Repository[];
  practice: boolean;
  secondary: boolean;
  check: boolean;
}

interface Window {
  readonly sg: {
    info(): Promise<AppInfo>;
    read(generation: number, request: ReadRequest): Promise<Page>;
    cancel(generation: number): Promise<void>;
    second(): Promise<void>;
    report(data: string): Promise<void>;
  };
}
