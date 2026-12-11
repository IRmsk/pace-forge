/* 控制台前端构建（pnpm + vite）：经典脚本 bundle。
 *
 * 源文件仍是 src/web/frontend 下的经典 script：按骨架顺序共享全局词法作用域
 * （core.js 头注释有说明）。这里不把它们改造成 ES module——迁移期它们仍要
 * 独立可跑；构建只做三件事：
 *   1. 按固定顺序把脚本拼成一个 bundle.js（顺序即原骨架顺序），拼完用 esbuild
 *      解析一遍当语法门（#86 那类多余 `{` 在构建期就炸）；
 *   2. 让 vite 处理 index.html 与 console.css（压缩、接线）；
 *   3. theme-boot.js 单独原样下发，由构建注入 </head>：首屏绘制前就需要
 *      data-theme，所以放在页头同步执行。
 *
 * Leaflet 改走 npm 依赖，由 Vue 应用（vite.app.config.ts）打包，这里不再拷贝
 * vendor。Vue 组件的 scoped 样式单独产出 assets/app.css，骨架只负责引用。
 *
 * 产物名固定（不带 hash），dist/ 随仓库提交：cargo 用 include_bytes! 嵌入，
 * 本地没装 pnpm 也能编；CI 里重新构建并 diff dist，钉住「提交的产物 == 源构建」。
 */
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { transform } from 'esbuild';
import { defineConfig, type Plugin } from 'vite';

const FRONTEND = resolve(import.meta.dirname, '../src/web/frontend');
/* 与旧骨架 <script src> 顺序一致；core.js 的顶层绑定被后面文件直接引用。 */
const ORDER = ['core', 'session', 'geo', 'pacing', 'generate', 'boot'];
// Vue 组件的 scoped 样式由 app 构建单独产出，骨架只负责引用；旧构建不处理它。
const APP_CSS_TAG = '<link rel="stylesheet" href="/assets/app.css">';

function classicBundle(): Plugin {
  return {
    name: 'pace-classic-bundle',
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
      const parts = ORDER.map((n) =>
        readFileSync(resolve(FRONTEND, `js/${n}.js`), 'utf8').replace(/\r\n/g, '\n'),
      );
      const source = parts.join('\n;\n');
      // 只解析不取输出：语法门，同时保持产物字节与源拼接一致（测试对着源断言）。
      await transform(source, { minify: false, target: 'es2020' });
      this.emitFile({ type: 'asset', fileName: 'js/bundle.js', source });
      // 主题引导脚本要在首屏绘制前执行，因此单独原样下发，不并入首页底部的 bundle。
      const themeBoot = readFileSync(resolve(FRONTEND, 'js/theme-boot.js'), 'utf8').replace(
        /\r\n/g,
        '\n',
      );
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
          .replace('<!--PACE_APP_CSS-->', APP_CSS_TAG)
          .replace('</head>', '<script src="/js/theme-boot.js"></script>\n</head>')
          .replace(
            '</body>',
            '<script src="/js/bundle.js"></script>\n<script src="/js/app.js"></script>\n</body>',
          )
          .replace(/\r\n/g, '\n');
      },
    },
  };
}

export default defineConfig({
  root: FRONTEND,
  publicDir: false,
  plugins: [classicBundle(), restoreSkeleton()],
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
