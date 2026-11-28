<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import type { HomebrewKind, HomebrewOverview, HomebrewPlan, HomebrewRestoreResult } from './packages'
import { workspaceError, type ActiveWorkspace } from './workspace'

const props = defineProps<{ workspace: ActiveWorkspace | null }>()
const emit = defineEmits<{ openWorkspace: []; openComponents: [] }>()

const overview = ref<HomebrewOverview | null>(null)
const plan = ref<HomebrewPlan | null>(null)
const restoreResult = ref<HomebrewRestoreResult | null>(null)
const loading = ref(false)
const restoring = ref(false)
const activeItemId = ref('')
const error = ref('')
const kindFilter = ref<'all' | HomebrewKind>('all')
const statusFilter = ref<'all' | 'missing' | 'installed' | 'unavailable'>('all')
const query = ref('')

const kindLabels: Record<HomebrewKind, string> = {
  formula: 'Formula · 命令行包',
  cask: 'Cask · 桌面应用',
  tap: 'Tap · 软件源',
  mas: 'MAS · App Store',
}

const statusLabels: Record<string, string> = {
  installed: '已安装',
  missing: '未安装 · 待恢复',
  unavailable: '平台不可用 · 恢复跳过',
  blocked: '缺少 Homebrew',
}

const filteredItems = computed(() => {
  const list = overview.value?.items ?? []
  const q = query.value.trim().toLowerCase()
  return list.filter(item => {
    if (kindFilter.value !== 'all' && item.kind !== kindFilter.value) return false
    if (statusFilter.value !== 'all' && item.status !== statusFilter.value) return false
    if (q && !item.name.toLowerCase().includes(q) && !(item.description?.toLowerCase().includes(q))) return false
    return true
  })
})

async function loadHomebrew() {
  if (!props.workspace?.remotePath || loading.value) return
  loading.value = true
  error.value = ''
  try {
    const remote = props.workspace.remotePath
    overview.value = await invoke<HomebrewOverview>('inspect_homebrew', { remote })
    plan.value = await invoke<HomebrewPlan>('plan_homebrew', { remote })
  } catch (cause) {
    error.value = workspaceError(cause)
  } finally {
    loading.value = false
  }
}

async function runRestore(onlyIds?: string[]) {
  if (!props.workspace?.remotePath || !plan.value || restoring.value) return
  restoring.value = true
  activeItemId.value = onlyIds?.length === 1 ? onlyIds[0] : '__all__'
  error.value = ''
  restoreResult.value = null
  try {
    restoreResult.value = await invoke<HomebrewRestoreResult>('restore_homebrew', {
      remote: props.workspace.remotePath,
      planId: plan.value.planId,
      onlyIds: onlyIds ?? null,
    })
    await loadHomebrew()
  } catch (cause) {
    error.value = workspaceError(cause)
  } finally {
    restoring.value = false
    activeItemId.value = ''
  }
}

watch(() => props.workspace?.remotePath, () => {
  restoreResult.value = null
  void loadHomebrew()
})
onMounted(() => { void loadHomebrew() })
</script>

<template>
  <div class="package-panel" data-panel="homebrew">
    <header>
      <div>
        <p class="eyebrow">跨平台包管理与环境恢复</p>
        <h1>Homebrew 管理</h1>
        <p>读取工作区 Brewfile 清单，明确区分 Formula 与 Cask；在 Linux 下自动识别 Homebrew on Linux 并将 macOS 专有 Cask 标记为不可用且在恢复时跳过。</p>
      </div>
    </header>

    <section v-if="!workspace" class="card" role="status">
      <h2>尚未设置工作区</h2>
      <p>请先在“工作区”中选择包含 <code>homebrew_bundle_export/Brewfile_*</code> 或 <code>Brewfile</code> 的共享配置目录。</p>
      <button type="button" @click="emit('openWorkspace')">前往工作区设置</button>
    </section>

    <template v-else>
      <section class="card" aria-labelledby="brew-manager-title">
        <div class="section-heading">
          <div>
            <h2 id="brew-manager-title">{{ overview?.managerDisplayName ?? 'Homebrew' }} 环境与清单概览</h2>
            <p class="path">共享配置目录：{{ workspace.remotePath }}</p>
          </div>
          <div class="component-actions">
            <button type="button" class="text-button" :disabled="loading || restoring" @click="loadHomebrew">
              {{ loading ? '正在扫描清单…' : '刷新包状态' }}
            </button>
            <button
              v-if="plan && plan.executable"
              type="button"
              :disabled="loading || restoring"
              @click="runRestore()"
            >
              {{ restoring && activeItemId === '__all__' ? '正在恢复缺失包…' : `一键恢复缺失项 (${plan.installCount})` }}
            </button>
            <button
              v-else-if="overview && overview.managerStatus !== 'ready'"
              type="button"
              class="secondary-button"
              @click="emit('openComponents')"
            >
              前往基础组件安装 {{ overview.managerDisplayName }}
            </button>
          </div>
        </div>

        <template v-if="overview">
          <div class="pkg-meta-grid">
            <div>
              <span class="pkg-meta-label">当前平台管理器</span>
              <strong>{{ overview.managerDisplayName }} ({{ overview.os }})</strong>
              <p class="field-help">
                <span :class="overview.managerStatus === 'ready' ? 'ready' : 'missing'">
                  {{ overview.managerStatus === 'ready' ? (overview.version || '已就绪') : '未安装或未就绪' }}
                </span>
                <span v-if="overview.executable" class="path"> · {{ overview.executable }}</span>
              </p>
            </div>
            <div>
              <span class="pkg-meta-label">Formula（命令行工具）</span>
              <strong>{{ overview.summary.installedFormulae }} / {{ overview.summary.totalFormulae }} 已安装</strong>
              <p class="field-help">待恢复 {{ overview.summary.missingFormulae }} 项 · macOS 与 Linux 通用</p>
            </div>
            <div>
              <span class="pkg-meta-label">Cask（macOS 桌面应用）</span>
              <strong v-if="overview.os === 'macos'">
                {{ overview.summary.installedCasks }} / {{ overview.summary.totalCasks }} 已安装
              </strong>
              <strong v-else class="unavailable-text">
                {{ overview.summary.unavailableCasks }} 项不可用（恢复时跳过）
              </strong>
              <p class="field-help">
                {{ overview.os === 'macos' ? `待恢复 ${overview.summary.missingCasks} 项` : 'Homebrew on Linux 不支持 Cask，已自动标记跳过' }}
              </p>
            </div>
            <div>
              <span class="pkg-meta-label">Tap（软件源）</span>
              <strong>{{ overview.summary.installedTaps }} / {{ overview.summary.totalTaps }} 已接入</strong>
              <p class="field-help">待接入 {{ overview.summary.missingTaps }} 项<span v-if="overview.summary.totalMas"> · MAS {{ overview.summary.totalMas }} 项</span></p>
            </div>
          </div>

          <p v-if="overview.sourceFiles.length" class="field-help">
            已加载清单文件：<code>{{ overview.sourceFiles.join('、') }}</code>
          </p>
          <p v-else class="note">当前共享配置目录下未找到 <code>homebrew_bundle_export/Brewfile_*</code> 或 <code>Brewfile</code>。</p>

          <p v-for="hint in overview.prerequisiteHints" :key="hint" class="note">{{ hint }}</p>
        </template>
        <p v-else-if="loading" role="status">正在读取 Brewfile 清单并核对本机已安装包…</p>
      </section>

      <section v-if="plan && (plan.warnings.length || restoreResult)" class="card" aria-labelledby="brew-plan-title">
        <h2 id="brew-plan-title">恢复策略与执行记录</h2>
        <p class="field-help">
          计划编号：<code>{{ plan.planId.slice(0, 16) }}</code> ·
          可执行安装 {{ plan.installCount }} 项 ·
          已安装跳过 {{ plan.skipInstalledCount }} 项 ·
          平台不可用自动跳过 {{ plan.skipUnavailableCount }} 项
        </p>
        <p v-for="warning in plan.warnings" :key="warning" class="note">{{ warning }}</p>
        <div v-if="restoreResult" class="install-result" :class="restoreResult.status === 'failed' ? 'failed' : 'succeeded'" role="status">
          <strong>
            恢复结果：已安装 {{ restoreResult.installed.length }} 项 ·
            不可用跳过 {{ restoreResult.skippedUnavailable.length }} 项 ·
            失败 {{ restoreResult.failed.length }} 项
          </strong>
          <p class="path">日志文件：{{ restoreResult.logPath }}</p>
          <ul v-if="restoreResult.failed.length">
            <li v-for="fail in restoreResult.failed" :key="fail.id">
              <span>{{ fail.id }}</span>
              <span class="error">{{ fail.message }}</span>
            </li>
          </ul>
        </div>
      </section>

      <p v-if="error" class="error" role="alert">{{ error }}</p>

      <section v-if="overview" class="card" aria-labelledby="brew-items-title">
        <div class="section-heading">
          <div>
            <h2 id="brew-items-title">软件包清单 ({{ filteredItems.length }} / {{ overview.items.length }})</h2>
            <p>按 Formula / Cask / Tap 分类查看，支持单项安装或整批恢复。</p>
          </div>
        </div>

        <div class="pkg-filter-bar">
          <div class="pkg-tabs" role="tablist" aria-label="Homebrew 包类型筛选">
            <button type="button" class="secondary-button" :class="{ active: kindFilter === 'all' }" @click="kindFilter = 'all'">
              全部 ({{ overview.items.length }})
            </button>
            <button type="button" class="secondary-button" :class="{ active: kindFilter === 'formula' }" @click="kindFilter = 'formula'">
              Formula ({{ overview.summary.totalFormulae }})
            </button>
            <button type="button" class="secondary-button" :class="{ active: kindFilter === 'cask' }" @click="kindFilter = 'cask'">
              Cask ({{ overview.summary.totalCasks }})
            </button>
            <button type="button" class="secondary-button" :class="{ active: kindFilter === 'tap' }" @click="kindFilter = 'tap'">
              Tap ({{ overview.summary.totalTaps }})
            </button>
            <button v-if="overview.summary.totalMas" type="button" class="secondary-button" :class="{ active: kindFilter === 'mas' }" @click="kindFilter = 'mas'">
              MAS ({{ overview.summary.totalMas }})
            </button>
          </div>
          <div class="pkg-search-row">
            <select v-model="statusFilter" aria-label="按安装状态筛选">
              <option value="all">全部状态</option>
              <option value="missing">待恢复 (Missing)</option>
              <option value="installed">已安装 (Installed)</option>
              <option value="unavailable">平台不可用 (Unavailable)</option>
            </select>
            <input v-model="query" type="search" placeholder="搜索包名或描述（如 git, bat, alfred）…" aria-label="搜索 Homebrew 包" />
          </div>
        </div>

        <p v-if="!filteredItems.length" class="field-help">没有匹配的 Homebrew 条目。</p>
        <ul v-else class="component-list">
          <li
            v-for="item in filteredItems"
            :key="item.id"
            class="component-row"
            :data-package-id="item.id"
            :data-package-kind="item.kind"
            :data-package-status="item.status"
          >
            <div class="component-heading">
              <div class="pkg-title-group">
                <span class="pkg-kind-badge" :class="item.kind">{{ kindLabels[item.kind] }}</span>
                <strong>{{ item.name }}</strong>
              </div>
              <div class="component-actions">
                <span class="pkg-status-badge" :class="item.status">
                  {{ item.kind === 'cask' && overview.os !== 'macos' ? 'Linux 不可用 · 恢复时跳过' : statusLabels[item.status] }}
                </span>
                <button
                  v-if="item.status === 'missing' && item.availableOnPlatform && overview.managerStatus === 'ready'"
                  type="button"
                  class="secondary-button"
                  :disabled="restoring || loading"
                  @click="runRestore([item.id])"
                >
                  {{ restoring && activeItemId === item.id ? '正在安装…' : '安装此项' }}
                </button>
              </div>
            </div>
            <p v-if="item.description" class="field-help">{{ item.description }}</p>
            <p v-if="item.reason" class="field-help">{{ item.reason }}</p>
            <p class="component-source">来源文件：<span class="path">{{ item.sourceFile }}</span></p>
          </li>
        </ul>
      </section>
    </template>
  </div>
</template>
