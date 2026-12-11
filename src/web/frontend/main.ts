/* Vue 应用入口：创建应用并挂到骨架里的 #vue-root。 */
import { createPinia } from 'pinia';
import { createApp } from 'vue';
import App from './App.vue';
import { installDesktopShell } from './lib/desktop-shell';

/* 旧书签可能还带着控制台口令，进入页面先把它从地址栏清掉。
 * CSP 是 `script-src 'self'`，这段只能放在打包后的应用里执行。 */
(() => {
  const url = new URL(location.href);
  if (!url.searchParams.has('token')) return;
  url.searchParams.delete('token');
  try {
    history.replaceState(null, '', url.href);
  } catch {
    location.replace(url.href);
  }
})();

installDesktopShell();

createApp(App).use(createPinia()).mount('#vue-root');
