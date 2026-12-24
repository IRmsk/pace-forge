import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import { ToastProvider, useToast } from '@/components/ui';

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function Page({ studio }: { studio: boolean }) {
  const toast = useToast();
  return (
    <>
      <button type="button" onClick={() => toast.push('已保存')}>
        保存
      </button>
      {studio && (
        <div ref={toast.actionsRef} data-height="88">
          操作条
        </div>
      )}
      <nav ref={toast.navigationRef} data-height="53">
        导航栏
      </nav>
    </>
  );
}

it('clears navigation and studio controls across resizes and page changes', () => {
  const callbacks = new Set<() => void>();
  vi.stubGlobal(
    'ResizeObserver',
    class {
      constructor(private callback: () => void) {}
      observe() {
        callbacks.add(this.callback);
      }
      disconnect() {
        callbacks.delete(this.callback);
      }
    },
  );
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (
    this: HTMLElement,
  ) {
    return new DOMRect(0, 0, 320, Number(this.dataset.height ?? 0));
  });
  const renderPage = (studio: boolean) => (
    <ToastProvider>
      <Page studio={studio} />
    </ToastProvider>
  );
  const { rerender, unmount } = render(renderPage(true));
  fireEvent.click(screen.getByText('保存'));
  const stack = screen.getByRole('status');
  expect(stack.style.bottom).toContain('141px');
  screen.getByRole('navigation').dataset.height = '73';
  act(() => {
    for (const measure of callbacks) measure();
  });
  expect(stack.style.bottom).toContain('161px');
  rerender(renderPage(false));
  expect(stack.style.bottom).toContain('73px');
  screen.getByRole('navigation').dataset.height = '0';
  act(() => {
    for (const measure of callbacks) measure();
  });
  expect(stack.style.bottom).not.toContain('73px');
  expect(stack.style.bottom).toContain('1rem');
  unmount();
  expect(callbacks.size).toBe(0);
});
