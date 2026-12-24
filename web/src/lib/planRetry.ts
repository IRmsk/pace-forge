import type { PlanIssue, PlanResponse } from '@/api/types';

export function normalizePlanIssues(
  plan: PlanResponse,
): { severity: 'fatal' | 'warn' | 'info'; text: string }[] {
  if (Array.isArray(plan.issueItems) && plan.issueItems.length > 0) {
    return plan.issueItems.map((item) => {
      const sev = item.severity === 'fatal' ? 'fatal' : item.severity === 'info' ? 'info' : 'warn';
      const prefix = item.code ? `[${item.code}] ` : '';
      return { severity: sev, text: `${prefix}${item.message || ''}` };
    });
  }
  return (plan.issues ?? []).map((item) => {
    if (typeof item === 'object' && item !== null) {
      const obj = item as PlanIssue;
      const sev = obj.severity === 'fatal' ? 'fatal' : obj.severity === 'info' ? 'info' : 'warn';
      return {
        severity: sev,
        text: `${obj.code ? `[${obj.code}] ` : ''}${obj.message || ''}`,
      };
    }
    const raw = String(item);
    const trimmed = raw.trim();
    if (trimmed.startsWith('✗') || trimmed.startsWith('×') || trimmed.includes('致命')) {
      return { severity: 'fatal', text: raw };
    }
    if (trimmed.startsWith('·') || trimmed.startsWith('•') || trimmed.includes('提示')) {
      return { severity: 'info', text: raw };
    }
    return { severity: 'warn', text: raw };
  });
}

export function passesSelfCheck(plan: PlanResponse) {
  return (
    plan.ok !== false &&
    !plan.error &&
    plan.blocked === false &&
    !plan.fatalCount &&
    !plan.warnCount &&
    !plan.stadiumFallback &&
    normalizePlanIssues(plan).every((issue) => issue.severity === 'info')
  );
}

// Pacing between rounds: a tight loop would burst into the online endpoint.
// The wait is abortable so leaving the page or switching accounts stops it.
function waitForNextRound(ms: number, signal: AbortSignal): Promise<void> {
  if (ms <= 0) return Promise.resolve();
  return new Promise((resolve, reject) => {
    if (signal.aborted) {
      reject(new DOMException('Aborted', 'AbortError'));
      return;
    }
    const timer = setTimeout(() => {
      signal.removeEventListener('abort', onAbort);
      resolve();
    }, ms);
    const onAbort = () => {
      clearTimeout(timer);
      reject(new DOMException('Aborted', 'AbortError'));
    };
    signal.addEventListener('abort', onAbort, { once: true });
  });
}

export async function drawPlan(
  generate: () => Promise<PlanResponse>,
  signal: AbortSignal,
  options: { delayMs?: number } = {},
): Promise<PlanResponse> {
  const delayMs = options.delayMs ?? 300;
  let last: PlanResponse = {};
  for (let round = 1; round <= 100; round++) {
    signal.throwIfAborted();
    try {
      last = await generate();
    } catch (error) {
      last = { ok: false, error: error instanceof Error ? error.message : String(error) };
    }
    signal.throwIfAborted();
    if (passesSelfCheck(last)) return last;
    if (round < 100) await waitForNextRound(delayMs, signal);
  }
  const reason = last.error || (last.stadiumFallback ? '未按所选操场模式生成' : last.issueSummary);
  return {
    ok: false,
    error: `抽卡生成 100 轮后仍未通过自检${reason ? `，最后一轮：${reason}` : ''}`,
    logs: last.logs,
  };
}
