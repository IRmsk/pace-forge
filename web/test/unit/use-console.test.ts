/* 接口错误分类：axios 对非 2xx 直接 reject，后端的 error/kind 在响应体里，
 * 必须带回 ConsoleError，否则 console_auth 会被当成普通 HTTP 错误。 */
import { beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
  get: vi.fn(),
  post: vi.fn(),
  del: vi.fn(),
  use: vi.fn(),
}));

vi.mock('axios', () => {
  const instance = {
    get: mocks.get,
    post: mocks.post,
    delete: mocks.del,
    interceptors: { request: { use: mocks.use } },
  };
  return {
    default: {
      create: () => instance,
      isAxiosError: (e: unknown) => Boolean((e as { isAxiosError?: boolean })?.isAxiosError),
    },
  };
});

import { api } from '../../../src/web/frontend/composables/useConsole';

describe('useConsole 错误分类', () => {
  beforeEach(() => {
    mocks.get.mockReset();
  });

  it('保留后端 error 与 kind', async () => {
    mocks.get.mockRejectedValue({
      isAxiosError: true,
      message: 'Request failed with status code 401',
      response: { status: 401, data: { ok: false, error: '需要控制台口令', kind: 'console_auth' } },
    });

    await expect(api.get('/api/console')).rejects.toMatchObject({
      name: 'ConsoleError',
      message: '需要控制台口令',
      status: 401,
      kind: 'console_auth',
    });
  });

  it('超时给出明确文案', async () => {
    mocks.get.mockRejectedValue({ isAxiosError: true, code: 'ECONNABORTED', message: 'timeout' });

    await expect(api.get('/api/me')).rejects.toThrow('请求超时');
  });

  it('没有响应时归为网络失败', async () => {
    mocks.get.mockRejectedValue({ isAxiosError: true, message: 'fetch failed' });

    await expect(api.get('/api/me')).rejects.toThrow('网络请求失败：fetch failed');
  });
});