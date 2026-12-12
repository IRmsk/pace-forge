/* 当前在看什么：预演结果，还是某条历史记录。
 *
 * 迁移时把「预览轨迹」「记录轨迹」做成了两个独立复选框，两套数据可以同时
 * 显示在图上，配速曲线也分两处出现，用户分不清眼前这块是哪来的。
 * 这里用一个显式模式统一：地图图层、结果区、记录详情都跟着它走。
 *
 * 单向：点记录 → record；生成/提交 → preview。不做「都不选」，避免地图空着。
 */
import { ref } from 'vue';

export type ViewMode = 'preview' | 'record';

const mode = ref<ViewMode>('preview');

export function useViewMode() {
  return {
    mode,
    setMode(next: ViewMode): void {
      mode.value = next;
    },
  };
}
