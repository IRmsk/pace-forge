/* 控制台接口封装：axios 负责超时与口令注入，这里负责拆开后端的
 * `{ok, data}` / `{ok:false, error, kind}` 信封，把失败统一抛成 ConsoleError。
 * `kind === 'console_auth'` 交给上层决定是否弹解锁层（面板里的请求通常碰不到）。 */
import axios, { type AxiosResponse } from 'axios';

interface ApiEnvelope<T> {
  ok?: boolean;
  data?: T;
  error?: string;
  kind?: string;
}

/// 接口失败的统一形态：`kind` 保留后端的错误分类，`status` 保留 HTTP 码。
export class ConsoleError extends Error {
  readonly status?: number;
  readonly kind?: string;

  constructor(message: string, status?: number, kind?: string) {
    super(message);
    this.name = 'ConsoleError';
    this.status = status;
    this.kind = kind;
  }
}

const CONSOLE_TOKEN_KEY = 'pace_console_token';
/// 要盖住最慢的合法请求（批量跑/提交含路网与瓦片拉取），不能把
/// 「服务端还在提交、前端已判超时」变成用户重试导致的重复提交。
const API_TIMEOUT_MS = 180_000;

function readConsoleToken(): string {
  try {
    return sessionStorage.getItem(CONSOLE_TOKEN_KEY) || '';
  } catch {
    return '';
  }
}

const http = axios.create({ timeout: API_TIMEOUT_MS });

http.interceptors.request.use((config) => {
  const token = readConsoleToken();
  if (token) config.headers.set('X-Pace-Token', token);
  return config;
});

function failure(e: unknown): ConsoleError {
  if (e instanceof ConsoleError) return e;
  if (axios.isAxiosError(e)) {
    if (e.code === 'ECONNABORTED' || e.code === 'ETIMEDOUT') {
      return new ConsoleError('请求超时：后端长时间无响应，请刷新重试');
    }
    if (!e.response) return new ConsoleError(`网络请求失败：${e.message}`);
    return new ConsoleError(`HTTP ${e.response.status}：${e.message}`, e.response.status);
  }
  return new ConsoleError(e instanceof Error ? e.message : String(e));
}

async function unwrap<T>(call: Promise<AxiosResponse<ApiEnvelope<T>>>): Promise<T> {
  let res: AxiosResponse<ApiEnvelope<T>>;
  try {
    res = await call;
  } catch (e) {
    throw failure(e);
  }
  const body = res.data;
  if (!body || typeof body.ok !== 'boolean') {
    throw new ConsoleError(`HTTP ${res.status}：响应不是预期的 JSON 结构`, res.status);
  }
  if (!body.ok) {
    throw new ConsoleError(body.error || '请求失败', res.status, body.kind);
  }
  return body.data as T;
}

export const api = {
  get: <T>(url: string, params?: Record<string, string>) =>
    unwrap<T>(http.get<ApiEnvelope<T>>(url, { params })),
  post: <T>(url: string, body?: unknown) => unwrap<T>(http.post<ApiEnvelope<T>>(url, body)),
  del: <T>(url: string) => unwrap<T>(http.delete<ApiEnvelope<T>>(url)),
};
