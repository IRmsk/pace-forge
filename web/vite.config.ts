/* 控制台前端构建（pnpm + vite）：经典脚本 bundle。
 *
 * 源文件仍是 src/web/frontend 下的经典 script：七个 js 按骨架顺序共享全局
 * 词法作用域（core.js 头注释有说明）。这里不把它们改造成 ES module——迁移期
 * 它们仍要独立可跑；构建只做四件事：
 *   1. 按固定顺序把七个 js 拼成一个 bundle.js（顺序即原骨架顺序），
 *      拼完用 esbuild 解析一遍当语法门（#86 那类多余 `{` 在构建期就炸）；
 *   2. 让 vite 处理 index.html 与 console.css（压缩、接线）；
 *   3. vendor/（Leaflet）原样拷进 dist，不改一个字节——它的 css 里
 *      url(images/…) 与运行期图标路径都按 /vendor/leaflet/ 写死；
 *   4. theme-boot.js 单独原样下发，由构建注入 </head>：首屏绘制前就需要
 *      data-theme，所以放在页头同步执行。
 *
 * Vue 应用走另一份配置（vite.app.config.ts），产物是 dist/js/app.js；两份
 * 构建先后写入同一个 dist，所以本配置的 emptyOutDir 保持 true，app 配置关掉。
 *
 * 产物名固定（不带 hash），dist/ 随仓库提交：cargo 用 include_bytes! 嵌入，
 * 本地不装 Node 工具链也能编；CI 里重新构建并 diff dist，钉住「提交的产物 == 源构建」。
 */
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { transform } from 'esbuild';
import { defineConfig, type Plugin } from 'vite';

const FRONTEND = resolve(import.meta.dirname, '../src/web/frontend');
/* 与旧骨架 <script src> 顺序一致；core.js 的顶层绑定被后面文件直接引用。 */
const ORDER = ['core', 'session', 'geo', 'pacing', 'generate', 'map', 'draw', 'boot'];
const LEAFLET = [
  'leaflet.js',
  'leaflet.css',
  'LICENSE',
  'images/marker-icon.png',
  'images/marker-icon-2x.png',
  'images/marker-shadow.png',
  'images/layers.png',
  'images/layers-2x.png',
];
const CSS_TAG = '<link rel="stylesheet" href="/vendor/leaflet/leaflet.css">';
const JS_TAG = '<script src="/vendor/leaflet/leaflet.js"></script>';
// Vue 组件的 scoped 样式由 app 构建单独产出，骨架只负责引用；旧构建不处理它。
const APP_CSS_TAG = '<link rel="stylesheet" href="/assets/app.css">';

function classicBundle(): Plugin {
  return {
    name: 'pace-classic-bundle',
    apply: 'build',
    // Leaflet 两个标签先摘掉，别让 vite 把它的 css 合并/改写 url()；
    // post 阶段再原样放回去。vendor 字节由 generateBundle 原样 emit。
    transformIndexHtml: {
      order: 'pre',
      handler(html) {
        return html
          .replace(CSS_TAG, '<!--PACE_LEAFLET_CSS-->')
          .replace(JS_TAG, '<!--PACE_LEAFLET_JS-->')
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
      for (const rel of LEAFLET) {
        this.emitFile({
          type: 'asset',
          fileName: `vendor/leaflet/${rel}`,
          source: readFileSync(resolve(FRONTEND, `vendor/leaflet/${rel}`)),
        });
      }
    },
  };
}

function restoreLeaflet(): Plugin {
  return {
    name: 'pace-restore-leaflet',
    apply: 'build',
    transformIndexHtml: {
      order: 'post',
      handler(html) {
        return html
          .replace('<!--PACE_LEAFLET_CSS-->', CSS_TAG)
          .replace('<!--PACE_LEAFLET_JS-->', JS_TAG)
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
  plugins: [classicBundle(), restoreLeaflet()],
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
