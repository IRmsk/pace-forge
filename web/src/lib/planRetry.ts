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

export async function drawPlan(
  generate: () => Promise<PlanResponse>,
  signal: AbortSignal,
): Promise<PlanResponse> {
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
  }
  const reason = last.error || (last.stadiumFallback ? '未按所选操场模式生成' : last.issueSummary);
  return {
    ok: false,
    error: `抽卡生成 100 轮后仍未通过自检${reason ? `，最后一轮：${reason}` : ''}`,
    logs: last.logs,
  };
}
