/* Vue 应用构建：迁移期与经典脚本 bundle 并行。
 *
 * 产物是 dist/js/app.js（lib 的 iife 格式，挂到骨架里的 #vue-root）。它与
 * `vite build` 的产物共用 dist，所以 emptyOutDir 必须关闭，否则会清掉旧产物。
 * 文件名不带 hash：CI 逐字节比对提交的 dist（见仓库根 CI 的 frontend job）。
 */
import { resolve } from 'node:path';
import vue from '@vitejs/plugin-vue';
import { defineConfig, type Plugin } from 'vite';

const FRONTEND = resolve(import.meta.dirname, '../src/web/frontend');
const NODE_MODULES = resolve(import.meta.dirname, 'node_modules');
const FRONTEND_URL = `${FRONTEND.replace(/\\/g, '/')}/`;

/* 前端源码在 src/web/frontend，依赖装在 web/node_modules。Vite 只沿 importer
 * 向上找 node_modules，找不到 web 这一层，所以把源码里的裸包名改从
 * web/node_modules 解析。只对前端源码生效：包体内部（pnpm 的 .pnpm 目录）
 * 仍按 Node 规则走，传递依赖才不会被改道。 */
function frontendNodeModules(): Plugin {
  return {
    name: 'pace-frontend-node-modules',
    enforce: 'pre',
    async resolveId(source, importer) {
      if (!importer?.replace(/\\/g, '/').startsWith(FRONTEND_URL)) return null;
      // 裸包名才需要处理：相对/绝对路径与 node: 都不会命中。
      if (!/^[a-zA-Z@][^/:]*(\/.*)?$/.test(source)) return null;
      return this.resolve(resolve(NODE_MODULES, source), importer, { skipSelf: true });
    },
  };
}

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
        assetFileNames: 'assets/[name][extname]',
      },
    },
  },
});
