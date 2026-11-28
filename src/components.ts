export type ComponentName = 'yoro' | 'command_line_tools' | 'git' | 'brew' | 'mise' | 'python3'
export type InstallMethod = 'official' | 'homebrew'
export type InstallOption = {
  method: InstallMethod
  label: string
  hint: string
  installMethod: string
  docsUrl: string
}
export type ToolState = {
  name: ComponentName
  displayName?: string
  status: 'ready' | 'missing' | 'broken' | 'blocked'
  executable: string | null
  version: string | null
  issue: string | null
  installSupported: boolean
  installMethod: string
  installHint: string
  docsUrl: string
  prerequisite: ComponentName | null
  prerequisiteHints?: string[]
  installLabel: string
  installOptions: InstallOption[]
  terminalReady: boolean
  terminalIssue: string | null
}
export type InstallJob = {
  id: string
  component: ComponentName
  method: InstallMethod
  status: 'running' | 'waiting' | 'succeeded' | 'failed'
  message: string
  logPath: string
  logTail: string
  exitCode: number | null
}
export const componentNames: Record<ComponentName, string> = {
  yoro: 'yoro CLI',
  command_line_tools: 'Apple 命令行工具',
  git: 'Git', brew: 'Homebrew', mise: 'mise', python3: 'Python 3',
}
export const installMethodNames: Record<InstallMethod, string> = {
  official: '官方方式', homebrew: 'Homebrew',
}
export function jobActive(job: InstallJob | null) {
  return job?.status === 'running' || job?.status === 'waiting'
}
