export type HomebrewKind = 'tap' | 'formula' | 'cask' | 'mas'
export type PackageItemStatus = 'installed' | 'missing' | 'unavailable' | 'blocked'

export type HomebrewPackageItem = {
  id: string
  kind: HomebrewKind
  name: string
  description: string | null
  sourceFile: string
  installed: boolean
  availableOnPlatform: boolean
  status: PackageItemStatus
  reason: string | null
}

export type HomebrewSummary = {
  totalTaps: number
  installedTaps: number
  missingTaps: number
  totalFormulae: number
  installedFormulae: number
  missingFormulae: number
  totalCasks: number
  installedCasks: number
  missingCasks: number
  unavailableCasks: number
  totalMas: number
}

export type HomebrewOverview = {
  os: string
  managerDisplayName: string
  managerStatus: string
  executable: string | null
  version: string | null
  prerequisiteHints: string[]
  sourceFiles: string[]
  summary: HomebrewSummary
  items: HomebrewPackageItem[]
}

export type HomebrewPlanStep = {
  id: string
  kind: HomebrewKind
  name: string
  action: 'install' | 'skip_installed' | 'skip_unavailable'
  command: string | null
  reason: string | null
}

export type HomebrewPlan = {
  planId: string
  os: string
  managerDisplayName: string
  managerStatus: string
  executable: boolean
  installCount: number
  skipUnavailableCount: number
  skipInstalledCount: number
  steps: HomebrewPlanStep[]
  warnings: string[]
}

export type HomebrewRestoreFailure = {
  id: string
  kind: string
  name: string
  message: string
}

export type HomebrewRestoreResult = {
  planId: string
  status: 'succeeded' | 'partial' | 'failed' | 'noop'
  installed: string[]
  skippedUnavailable: string[]
  skippedInstalled: string[]
  failed: HomebrewRestoreFailure[]
  logPath: string
}

export type MiseToolItem = {
  id: string
  name: string
  backend: string
  desiredVersion: string
  installedVersions: string[]
  installed: boolean
  status: PackageItemStatus
  sourceFile: string
}

export type MiseSummary = {
  totalTools: number
  installedTools: number
  missingTools: number
  coreTools: number
  npmTools: number
}

export type MiseOverview = {
  os: string
  managerDisplayName: string
  managerStatus: string
  executable: string | null
  version: string | null
  sourceFile: string | null
  summary: MiseSummary
  items: MiseToolItem[]
}

export type MisePlanStep = {
  id: string
  name: string
  backend: string
  desiredVersion: string
  action: 'install' | 'skip_installed'
  command: string | null
  reason: string | null
}

export type MisePlan = {
  planId: string
  os: string
  managerStatus: string
  sourceFile: string | null
  executable: boolean
  installCount: number
  skipInstalledCount: number
  steps: MisePlanStep[]
  warnings: string[]
}

export type MiseRestoreFailure = {
  id: string
  name: string
  desiredVersion: string
  message: string
}

export type MiseRestoreResult = {
  planId: string
  status: 'succeeded' | 'partial' | 'failed' | 'noop'
  installed: string[]
  skippedInstalled: string[]
  failed: MiseRestoreFailure[]
  logPath: string
}
