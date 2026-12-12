/* 前端源码在 src/web/frontend，依赖装在 web/node_modules。Vite/Vitest 只沿
 * importer 向上找 node_modules，找不到 web 这一层。这里把前端源码里的裸包名
 * 改从 web/node_modules 解析；包体内部仍按 Node 规则走，传递依赖不会被改道。
 * vite.app.config.ts 与 vitest.config.ts 共用这一份规则。 */
import { resolve } from 'node:path';
import type { Plugin } from 'vite';

export const FRONTEND = resolve(import.meta.dirname, '../src/web/frontend');
export const NODE_MODULES = resolve(import.meta.dirname, 'node_modules');
const FRONTEND_URL = `${FRONTEND.replace(/\\/g, '/')}/`;

export function frontendNodeModules(): Plugin {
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
