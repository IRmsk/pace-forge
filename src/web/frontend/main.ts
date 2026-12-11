/* Vue 应用入口。迁移期只负责创建应用并挂到骨架里的 #vue-root，Pinia 先装上，
 * 面板与 store 逐步接入（见 docs 的迁移任务书）。 */
import { createPinia } from 'pinia';
import { createApp } from 'vue';
import App from './App.vue';

createApp(App).use(createPinia()).mount('#vue-root');
