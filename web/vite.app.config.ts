/* Vue 应用构建：产出 dist/js/app.js（lib 的 iife 格式）与 assets/app.css。
 * 它与骨架构建（vite.config.ts）共用 dist，所以 emptyOutDir 必须关闭，
 * 否则会清掉 index.html、console.css 与 theme-boot.js。
 * 文件名不带 hash：CI 逐字节比对提交的 dist（见仓库根 CI 的 frontend job）。
 *
 * 依赖解析的目录规则见 frontend-resolve.ts（源码与 node_modules 不在同一棵
 * 向上查找链上）。
 */
import { resolve } from 'node:path';
import vue from '@vitejs/plugin-vue';
import { defineConfig } from 'vite';
import { FRONTEND, frontendNodeModules } from './frontend-resolve';

export default defineConfig({
  publicDir: false,
  plugins: [frontendNodeModules(), vue()],
  // lib 模式不会自动替换 NODE_ENV，而 Vue 的产物里有 process.env.NODE_ENV 分支；
  // 浏览器没有 process，不替换会让整个 app.js 在执行首行就崩。
  define: {
    'process.env.NODE_ENV': JSON.stringify('production'),
  },
  build: {
    outDir: resolve(import.meta.dirname, 'dist'),
    emptyOutDir: false,
    cssCodeSplit: false,
    lib: {
      entry: resolve(FRONTEND, 'main.ts'),
      name: 'PaceConsoleApp',
      formats: ['iife'],
    },
    rollupOptions: {
      output: {
        entryFileNames: 'js/app.js',
        // 组件的 scoped 样式统一叫 app.css；文件名不带 hash 是产物可复现的要求。
        assetFileNames: (info) =>
          (info.names || []).some((n) => n.endsWith('.css'))
            ? 'assets/app.css'
            : 'assets/[name][extname]',
      },
    },
  },
});
