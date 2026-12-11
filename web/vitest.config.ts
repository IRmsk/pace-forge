/* Vitest：挂载 Vue 组件做行为测试（不用 eval(bundle)）。
 *
 * 只收 test/unit 下的 .test.ts；test/*.test.mjs 仍由 node --test 跑（旧脚本的
 * jsdom harness）。依赖解析规则与 vite.app.config.ts 共用 frontend-resolve.ts。 */
import { resolve } from 'node:path';
import vue from '@vitejs/plugin-vue';
import { defineConfig } from 'vitest/config';
import { frontendNodeModules } from './frontend-resolve';

export default defineConfig({
  plugins: [frontendNodeModules(), vue()],
  define: {
    'process.env.NODE_ENV': JSON.stringify('test'),
  },
  // 测试与组件都在仓库根下的 src/，不在 web/ 这一层。
  server: {
    fs: { allow: [resolve(import.meta.dirname, '..')] },
  },
  test: {
    environment: 'jsdom',
    include: ['test/unit/**/*.test.ts'],
  },
});
