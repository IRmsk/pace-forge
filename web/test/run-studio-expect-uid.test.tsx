import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { AccountItem } from '@/api/types';
import { ToastProvider } from '@/components/ui';
import { RunStudioPage } from '@/pages/RunStudioPage';

vi.mock('@/components/LeafletMap', () => ({ LeafletMap: () => <div data-testid="map" /> }));

function jsonBody(body: unknown, status = 200): Response {
  return new Response(JSON.stringify({ ok: true, data: body }), {
    status,
    headers: { 'content-type': 'application/json' },
  });
}

function makeAccount(id: string, label: string, current: boolean): AccountItem {
  return {
    id,
    username: '13800000000',
    label,
    name: label,
    school: 'A 校',
    uid: `u-${id}`,
    unid: `n-${id}`,
    loggedIn: true,
    enabled: true,
    hasPassword: true,
    lastLoginMs: 0,
    lastSubmitMs: 0,
    current,
  };
}

function setupFetch() {
  const bodies: Record<string, unknown[]> = {};
  const fetchMock = vi.fn(async (input: string | URL, init?: RequestInit) => {
    const path = String(input).split('?')[0];
    const method = init?.method ?? 'GET';
    if (init?.body) {
      const list = bodies[path] ?? [];
      list.push(JSON.parse(String(init.body)));
      bodies[path] = list;
    }
    if (path === '/api/accounts') {
      return jsonBody({
        count: 2,
        ready: 2,
        current: 'acc-1',
        accounts: [makeAccount('acc-1', '一号', true), makeAccount('acc-2', '二号', false)],
      });
    }
    if (path === '/api/fences') return jsonBody({ count: 0, fences: [] });
    if (path === '/api/presets') return jsonBody({ count: 0, items: [] });
    if (path === '/api/run' && method === 'POST') {
      return jsonBody({ submitted: true, recordId: 42 });
    }
    return jsonBody(null);
  });
  vi.stubGlobal('fetch', fetchMock);
  return bodies;
}

function renderPage() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <ToastProvider>
        <RunStudioPage />
      </ToastProvider>
    </QueryClientProvider>,
  );
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe('RunStudioPage expectUid', () => {
  it('shows the target account in the confirm dialog and sends expectUid on submit', async () => {
    const bodies = setupFetch();
    renderPage();
    // 草稿按账号落 sessionStorage，说明 accounts 已加载、currentAccountId 已就绪
    await vi.waitFor(() =>
      expect(window.sessionStorage.getItem('pace_forge_run_studio_draft_v2:acc-1')).toBeTruthy(),
    );

    const submitButtons = await screen.findAllByRole('button', { name: /提交成绩/ });
    fireEvent.click(submitButtons[0]);

    expect(await screen.findByText('提交到账号')).toBeTruthy();
    expect(await screen.findByText('一号')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: '确认提交' }));
    await vi.waitFor(() => expect(bodies['/api/run']?.length).toBe(1));

    const payload = bodies['/api/run'][0] as Record<string, unknown>;
    expect(payload.expectUid).toBe('acc-1');
  });
});
