export type SshFileKind = 'privateKey' | 'publicKey' | 'config' | 'knownHosts' | 'authorizedKeys'

export type ImportedSshFile = {
  name: string
  kind: SshFileKind
  source: string
  destination: string
  copied: boolean
  linked: boolean
}

export type SshImportResult = {
  files: ImportedSshFile[]
  hosts: string[]
}

export type SshConnectivity = {
  host: string
  status:
    | 'connected'
    | 'keyMissing'
    | 'authFailed'
    | 'hostKeyFailed'
    | 'dnsFailed'
    | 'timeout'
    | 'refused'
    | 'failed'
  message: string
  detail: string
}

export type SshConnectionInfo = {
  host: string
  hostname: string
  user: string
  port: string
  command: string
  keyStatus: 'available' | 'missing' | 'unknown'
  keyMessage: string
}

export function sshHostLabel(host: string): string {
  const providers: Record<string, string> = {
    'github.com': 'GitHub',
    'gitlab.com': 'GitLab',
    'gitee.com': 'Gitee',
    'bitbucket.org': 'Bitbucket',
  }
  return providers[host] ? `${providers[host]} · ${host}` : host
}
