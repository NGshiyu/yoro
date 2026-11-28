<script setup lang="ts">
import { nextTick, onMounted, ref, watch, type UnwrapNestedRefs } from 'vue'
import PermissionsPanel from './PermissionsPanel.vue'
import type { usePermissions } from './usePermissions'

const props = defineProps<{ state: UnwrapNestedRefs<ReturnType<typeof usePermissions>> }>()
const emit = defineEmits<{ close: [] }>()
const dialog = ref<HTMLDialogElement | null>(null)
const continueButton = ref<HTMLButtonElement | null>(null)
const previousFocus = ref<HTMLElement | null>(null)

async function synchronizeDialog() {
  await nextTick()
  if (props.state.guideOpen && !dialog.value?.open) {
    previousFocus.value = document.activeElement instanceof HTMLElement ? document.activeElement : null
    dialog.value?.showModal()
    continueButton.value?.focus()
  } else if (!props.state.guideOpen && dialog.value?.open) {
    dialog.value.close()
  }
}
function closeGuide() {
  emit('close')
  previousFocus.value?.focus()
}
watch(() => props.state.guideOpen, synchronizeDialog)
onMounted(synchronizeDialog)
</script>

<template>
  <dialog ref="dialog" class="permission-dialog" aria-labelledby="permission-guide-title" aria-describedby="permission-guide-description" @cancel.prevent="closeGuide" @close="closeGuide">
    <div class="permission-dialog-body">
      <h1 id="permission-guide-title">开始前，检查所需权限</h1>
      <p id="permission-guide-description">部分权限需要你在系统设置中确认，或在安装时认证。你可以现在处理，也可以继续使用 yoro，稍后在设置中查看。</p>
      <PermissionsPanel :state="state" id-prefix="startup" />
    </div>
    <footer class="permission-dialog-footer">
      <span class="field-help">继续使用不会授予权限，也不会开始安装。</span>
      <button ref="continueButton" type="button" @click="closeGuide">继续使用 yoro</button>
    </footer>
  </dialog>
</template>
