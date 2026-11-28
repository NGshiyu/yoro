<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import type { MiseOverview, MisePlan, MiseRestoreResult } from './packages'
import { workspaceError, type ActiveWorkspace } from './workspace'

const props = defineProps<{ workspace: ActiveWorkspace | null }>()
const emit = defineEmits<{ openWorkspace: []; openComponents: [] }>()

const overview = ref<MiseOverview | null>(null)
const plan = ref<MisePlan | null>(null)
const restoreResult = ref<MiseRestoreResult | null>(null)
const loading = ref(false)
const restoring = ref(false)
const activeItemId = ref('')
const error = ref('')
const backendFilter = ref<'all' | 'core' | 'npm'>('all')
const statusFilter = ref<'all' | 'missing' | 'installed'>('all')
const query = ref('')

const statusLabels: Record<string, string> = {
  installed: '已安装',
  missing: '未安装 · 待恢复',
  blocked: '缺少 mise',
}

const filteredItems = computed(() => {
  const list = overview.value?.items ?? []
  const q = query.value.trim().toLowerCase()
  return list.filter(item => {
    if (backendFilter.value === 'npm' && item.backend !== 'npm') return false
    if (backendFilter.value === 'core' && item.backend === 'npm') return false
    if (statusFilter.value !== 'all' && item.status !== statusFilter.value) return false
    if (q && !item.name.toLowerCase().includes(q) && !item.desiredVersion.toLowerCase().includes(q)) return false
    return true
  })
})

async function loadMise() {
  if (!props.workspace?.remotePath || loading.value) return
  loading.value = true
  error.value = ''
  try {
    const remote = props.workspace.remotePath
    overview.value = await invoke<MiseOverview>('inspect_mise', { remote })
    plan.value = await invoke<MisePlan>('plan_mise', { remote })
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
    restoreResult.value = await invoke<MiseRestoreResult>('restore_mise', {
      remote: props.workspace.remotePath,
      planId: plan.value.planId,
      onlyIds: onlyIds ?? null,
    })
    await loadMise()
  } catch (cause) {
    error.value = workspaceError(cause)
  } finally {
    restoring.value = false
    activeItemId.value = ''
  }
}

watch(() => props.workspace?.remotePath, () => {
  restoreResult.value = null
  void loadMise()
})
onMounted(() => { void loadMise() })
</script>

<template>
  <div class="package-panel" data-panel="mise">
    <header>
      <div>
        <p class="eyebrow">跨平台运行时与开发工具恢复</p>
        <h1>mise 管理</h1>
        <p>解析工作区 <code>mise/config.toml</code> 的 <code>[tools]</code> 清单，统一管理 macOS 与 Linux 上的语言运行时及全局 CLI 工具。</p>
      </div>
    </header>

    <section v-if="!workspace" class="card" role="status">
      <h2>尚未设置工作区</h2>
      <p>请先在“工作区”中选择包含 <code>configs/runtime_versions_manager/mise/config.toml</code> 或 <code>mise.toml</code> 的共享配置目录。</p>
      <button type="button" @click="emit('openWorkspace')">前往工作区设置</button>
    </section>

    <template v-else>
      <section class="card" aria-labelledby="mise-manager-title">
        <div class="section-heading">
          <div>
            <h2 id="mise-manager-title">mise 环境与工具概览</h2>
            <p class="path">共享配置目录：{{ workspace.remotePath }}</p>
          </div>
          <div class="component-actions">
            <button type="button" class="text-button" :disabled="loading || restoring" @click="loadMise">
              {{ loading ? '正在扫描工具…' : '刷新工具状态' }}
            </button>
            <button
              v-if="plan && plan.executable"
              type="button"
              :disabled="loading || restoring"
              @click="runRestore()"
            >
              {{ restoring && activeItemId === '__all__' ? '正在恢复缺失工具…' : `一键恢复缺失工具 (${plan.installCount})` }}
            </button>
            <button
              v-else-if="overview && overview.managerStatus !== 'ready'"
              type="button"
              class="secondary-button"
              @click="emit('openComponents')"
            >
              前往基础组件安装 mise
            </button>
          </div>
        </div>

        <template v-if="overview">
          <div class="pkg-meta-grid">
            <div>
              <span class="pkg-meta-label">mise 状态</span>
              <strong>mise ({{ overview.os }})</strong>
              <p class="field-help">
                <span :class="overview.managerStatus === 'ready' ? 'ready' : 'missing'">
                  {{ overview.managerStatus === 'ready' ? (overview.version || '已就绪') : '未安装或未就绪' }}
                </span>
                <span v-if="overview.executable" class="path"> · {{ overview.executable }}</span>
              </p>
            </div>
            <div>
              <span class="pkg-meta-label">全部受管工具</span>
              <strong>{{ overview.summary.installedTools }} / {{ overview.summary.totalTools }} 已就绪</strong>
              <p class="field-help">待安装 {{ overview.summary.missingTools }} 项</p>
            </div>
            <div>
              <span class="pkg-meta-label">核心语言运行时 (Core)</span>
              <strong>{{ overview.summary.coreTools }} 项</strong>
              <p class="field-help">Node / Go / Rust / Python / Java 等</p>
            </div>
            <div>
              <span class="pkg-meta-label">NPM 全局 CLI (npm:)</span>
              <strong>{{ overview.summary.npmTools }} 项</strong>
              <p class="field-help">通过 mise npm 后端跨平台托管</p>
            </div>
          </div>

          <p v-if="overview.sourceFile" class="field-help">
            已加载配置文件：<code>{{ overview.sourceFile }}</code>
          </p>
          <p v-else class="note">当前共享配置目录下未找到 <code>mise/config.toml</code> 或 <code>mise.toml</code>。</p>
        </template>
        <p v-else-if="loading" role="status">正在读取 mise 配置并查询已安装工具版本…</p>
      </section>

      <section v-if="plan && (plan.warnings.length || restoreResult)" class="card" aria-labelledby="mise-plan-title">
        <h2 id="mise-plan-title">恢复计划与执行记录</h2>
        <p class="field-help">
          计划编号：<code>{{ plan.planId.slice(0, 16) }}</code> ·
          待安装 {{ plan.installCount }} 项 ·
          已就绪跳过 {{ plan.skipInstalledCount }} 项
        </p>
        <p v-for="warning in plan.warnings" :key="warning" class="note">{{ warning }}</p>
        <div v-if="restoreResult" class="install-result" :class="restoreResult.status === 'failed' ? 'failed' : 'succeeded'" role="status">
          <strong>
            恢复结果：已安装 {{ restoreResult.installed.length }} 项 ·
            已就绪跳过 {{ restoreResult.skippedInstalled.length }} 项 ·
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

      <section v-if="overview" class="card" aria-labelledby="mise-items-title">
        <div class="section-heading">
          <div>
            <h2 id="mise-items-title">受管工具清单 ({{ filteredItems.length }} / {{ overview.items.length }})</h2>
            <p>对比期望版本与本机已安装版本，支持按需恢复单个工具或全部缺失工具。</p>
          </div>
        </div>

        <div class="pkg-filter-bar">
          <div class="pkg-tabs" role="tablist" aria-label="mise 后端类型筛选">
            <button type="button" class="secondary-button" :class="{ active: backendFilter === 'all' }" @click="backendFilter = 'all'">
              全部 ({{ overview.items.length }})
            </button>
            <button type="button" class="secondary-button" :class="{ active: backendFilter === 'core' }" @click="backendFilter = 'core'">
              核心运行时 ({{ overview.summary.coreTools }})
            </button>
            <button type="button" class="secondary-button" :class="{ active: backendFilter === 'npm' }" @click="backendFilter = 'npm'">
              NPM 全局工具 ({{ overview.summary.npmTools }})
            </button>
          </div>
          <div class="pkg-search-row">
            <select v-model="statusFilter" aria-label="按安装状态筛选">
              <option value="all">全部状态</option>
              <option value="missing">待恢复 (Missing)</option>
              <option value="installed">已安装 (Installed)</option>
            </select>
            <input v-model="query" type="search" placeholder="搜索工具名称或版本（如 node, rust, npm:@antfu/ni）…" aria-label="搜索 mise 工具" />
          </div>
        </div>

        <p v-if="!filteredItems.length" class="field-help">没有匹配的 mise 工具条目。</p>
        <ul v-else class="component-list">
          <li
            v-for="item in filteredItems"
            :key="item.id"
            class="component-row"
            :data-tool-id="item.id"
            :data-tool-backend="item.backend"
            :data-tool-status="item.status"
          >
            <div class="component-heading">
              <div class="pkg-title-group">
                <span class="pkg-kind-badge" :class="item.backend === 'npm' ? 'cask' : 'formula'">
                  {{ item.backend === 'npm' ? 'NPM CLI' : 'Core Runtime' }}
                </span>
                <strong>{{ item.name }}</strong>
                <code>@{{ item.desiredVersion }}</code>
              </div>
              <div class="component-actions">
                <span class="pkg-status-badge" :class="item.status">
                  {{ statusLabels[item.status] || item.status }}
                </span>
                <button
                  v-if="item.status === 'missing' && overview.managerStatus === 'ready'"
                  type="button"
                  class="secondary-button"
                  :disabled="restoring || loading"
                  @click="runRestore([item.id])"
                >
                  {{ restoring && activeItemId === item.id ? '正在安装…' : '安装此工具' }}
                </button>
              </div>
            </div>
            <p class="field-help">
              期望版本：<code>{{ item.desiredVersion }}</code> ·
              本机已安装：<code>{{ item.installedVersions.length ? item.installedVersions.join(', ') : '未安装' }}</code>
            </p>
            <p class="component-source">来源文件：<span class="path">{{ item.sourceFile }}</span></p>
          </li>
        </ul>
      </section>
    </template>
  </div>
</template>
