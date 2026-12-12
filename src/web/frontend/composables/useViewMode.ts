/* 当前在看什么：预演结果，还是某条历史记录。
 *
 * 迁移时把「预览轨迹」「记录轨迹」做成了两个独立复选框，两套数据可以同时
 * 显示在图上，配速曲线也分两处出现，用户分不清眼前这块是哪来的。
 * 这里用一个显式模式统一：地图图层、结果区、记录详情都跟着它走。
 *
 * 两种对象各自记住自己的归属信息，归属栏的切换按钮据此在两者之间来回切；
 * 切回预演不重新生成，切回记录也不重新拉详情。
 */
import { computed, ref } from 'vue';

export type ViewMode = 'preview' | 'record';

/** 中栏归属栏的显示内容：关键参数与状态。 */
export interface ViewMeta {
  detail: string;
  badge: string;
}

const initialPreview: ViewMeta = { detail: '尚未生成', badge: '' };

const mode = ref<ViewMode>('preview');
const previewInfo = ref<ViewMeta>({ ...initialPreview });
const recordInfo = ref<ViewMeta | null>(null);

/** 当前对象的归属信息；记录视角没有记录时退回预演的初始文案。 */
const meta = computed<ViewMeta>(() =>
  mode.value === 'record' && recordInfo.value ? recordInfo.value : previewInfo.value,
);
/** 至少选中过一条记录，归属栏的「历史记录」才可点。 */
const hasRecord = computed(() => recordInfo.value !== null);

export function useViewMode() {
  return {
    mode,
    meta,
    hasRecord,
    /// 切换视角并写明当前对象；两种对象各存一份，切换时不互相覆盖。
    /// `switchView = false` 只更新缓存：请求在途时用户切去记录视角，
    /// 后台完成/失败回来不能把用户正在看的对象顶掉。
    setView(next: ViewMode, nextMeta: ViewMeta, switchView = true): void {
      if (next === 'record') recordInfo.value = nextMeta;
      else previewInfo.value = nextMeta;
      if (switchView) mode.value = next;
    },
    /// 归属栏按钮切换：没有选中过记录时不允许切到记录视角。
    switchTo(next: ViewMode): void {
      if (next === 'record' && !recordInfo.value) return;
      mode.value = next;
    },
    /// 切号是重置点：旧账号的预演与记录都不能留在归属栏里。
    resetView(): void {
      previewInfo.value = { ...initialPreview };
      recordInfo.value = null;
      mode.value = 'preview';
    },
  };
}
