/* 深浅色主题：首屏由 theme-boot.js 写好 data-theme，这里接管手动切换与
 * 「未手动选择时跟随系统」。KEY 与 theme-boot.js 保持一致。 */
import { computed, ref } from 'vue';

type Theme = 'light' | 'dark';

const THEME_KEY = 'pace.theme';
const theme = ref<Theme>('dark');
let installed = false;

function savedTheme(): Theme | '' {
  try {
    const v = localStorage.getItem(THEME_KEY);
    return v === 'light' || v === 'dark' ? v : '';
  } catch {
    return '';
  }
}

/* APK 外壳（MainActivity 注入的 pfShell）需要同步系统栏颜色；
 * 浏览器与桌面窗口没有这个对象，可选调用即可。 */
type Shell = { setTheme?: (theme: Theme) => void };

function apply(next: Theme, persist: boolean): void {
  document.documentElement.setAttribute('data-theme', next);
  theme.value = next;
  try {
    (window as unknown as { pfShell?: Shell }).pfShell?.setTheme?.(next);
  } catch {
    // 外壳接口异常不影响页面本身换色。
  }
  if (persist) {
    try {
      localStorage.setItem(THEME_KEY, next);
    } catch {
      // 隐私模式禁写：本次会话仍然生效。
    }
  }
}

function install(): void {
  if (installed) return;
  installed = true;
  apply(document.documentElement.getAttribute('data-theme') === 'light' ? 'light' : 'dark', false);
  if (!window.matchMedia) return;
  const mq = window.matchMedia('(prefers-color-scheme: light)');
  mq.addEventListener?.('change', (event) => {
    if (!savedTheme()) apply(event.matches ? 'light' : 'dark', false);
  });
}

export function useTheme() {
  install();
  const isLight = computed(() => theme.value === 'light');
  const toggle = (): void => {
    apply(theme.value === 'light' ? 'dark' : 'light', true);
  };
  return { theme, isLight, toggle };
}
