/* 控制台骨架构建（pnpm + vite）：console.css、theme-boot.js 与 index.html。
 *
 * Vue 应用由 vite.app.config.ts 单独产出 app.js 与 app.css；本配置只做三件事：
 *   1. 让 vite 处理 index.html 与 console.css（压缩、接线）；
 *   2. theme-boot.js 单独原样下发：首屏绘制前就需要 data-theme，所以由构建
 *      注入 </head> 同步执行；
 *   3. 把 app.js / app.css 的引用留给 post 阶段注入——它们由第二次构建产出。
 *
 * 产物名固定（不带 hash），dist/ 随仓库提交：CI 重新构建并 diff dist，
 * 钉住「提交的产物 == 源构建」。
 */
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { transform } from 'esbuild';
import { defineConfig, type Plugin } from 'vite';

const FRONTEND = resolve(import.meta.dirname, '../src/web/frontend');
const APP_CSS_TAG = '<link rel="stylesheet" href="/assets/app.css">';

function skeletonAssets(): Plugin {
  return {
    name: 'pace-skeleton-assets',
    apply: 'build',
    transformIndexHtml: {
      order: 'pre',
      handler(html) {
        return html
          .replace(APP_CSS_TAG, '<!--PACE_APP_CSS-->')
          .replace(/[ \t]*<script src="\/js\/[a-z]+\.js"><\/script>\r?\n/g, '');
      },
    },
    async generateBundle() {
      // Windows 检出可能是 CRLF；统一成 LF，保证各平台产物逐字节一致。
      const themeBoot = readFileSync(resolve(FRONTEND, 'js/theme-boot.js'), 'utf8').replace(
        /\r\n/g,
        '\n',
      );
      // 只解析不取输出：语法门，同时保持产物字节与源一致（测试对着源断言）。
      await transform(themeBoot, { minify: false, target: 'es2020' });
      this.emitFile({ type: 'asset', fileName: 'js/theme-boot.js', source: themeBoot });
    },
  };
}

function restoreSkeleton(): Plugin {
  return {
    name: 'pace-restore-skeleton',
    apply: 'build',
    transformIndexHtml: {
      order: 'post',
      handler(html) {
        return html
          .replace('<!--PACE_APP_CSS-->', '')
          .replace('</head>', `${APP_CSS_TAG}\n<script src="/js/theme-boot.js"></script>\n</head>`)
          .replace('</body>', '<script src="/js/app.js"></script>\n</body>')
          .replace(/\r\n/g, '\n');
      },
    },
  };
}

export default defineConfig({
  root: FRONTEND,
  publicDir: false,
  plugins: [skeletonAssets(), restoreSkeleton()],
  build: {
    outDir: resolve(import.meta.dirname, 'dist'),
    emptyOutDir: true,
    assetsInlineLimit: 0,
    rollupOptions: {
      output: {
        assetFileNames: (info) =>
          (info.names || []).some((n) => n.endsWith('.css'))
            ? 'assets/console.css'
            : 'assets/[name][extname]',
        entryFileNames: 'js/[name].js',
      },
    },
  },
});
