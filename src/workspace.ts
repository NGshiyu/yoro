export type WorkspaceMode = 'create' | 'existing'

export type ActiveWorkspace = {
  repositoryUrl?: string | null
  workspaceId: string
  mode: WorkspaceMode
  remotePath: string
  localPath: string
}

export type WorkspaceContext = {
  homePath: string
  defaultParentPath: string
  current: ActiveWorkspace | null
  issue: string | null
}

export type WorkspaceRequest = {
  repositoryUrl?: string | null
  mode: WorkspaceMode
  parentPath: string | null
  remotePath: string | null
  localPath: string | null
}

export type WorkspacePreview = {
  repositoryUrl?: string | null
  planId: string
  mode: WorkspaceMode
  parentPath: string | null
  remotePath: string
  localPath: string
  changes: { path: string; kind: string; content: string | null }[]
  notices: string[]
}

export function workspaceError(cause: unknown): string {
  if (typeof cause === 'object' && cause !== null && 'message' in cause) {
    return String(cause.message)
  }
  return String(cause)
}
