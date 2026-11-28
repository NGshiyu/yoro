export function configStatus(status: string) {
  return ({ ready: '配置有效', missing: '配置文件不存在', invalid: '配置格式无效', unknown: '无法读取配置文件' } as Record<string, string>)[status] ?? '状态未知'
}
export function riskLabel(risk: string) {
  return ({ none: '未发现需确认项', inspect_options: '需检查具体选项', confirmation: '执行前需确认', unknown: '影响待评估' } as Record<string, string>)[risk] ?? '影响待评估'
}
export function changeLabel(kind: string) {
  return ({ create_directory: '创建目录', create_file: '创建空配置', backup_registration: '备份工作区记录', save_registration: '保存工作区记录' } as Record<string, string>)[kind] ?? '更新工作区记录'
}
