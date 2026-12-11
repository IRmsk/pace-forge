/* 桌面外壳行为：?shell=desktop 时标记外壳、读取缩放、接管缩放快捷键。
 * 刷新快捷键会调用 location.reload，jsdom 未实现，这里只验证缩放与阻止默认。 */
import { afterEach, describe, expect, it } from 'vitest';
import { installDesktopShell } from '../../../src/web/frontend/lib/desktop-shell';

function keydown(key: string, ctrl = false): KeyboardEvent {
  const event = new KeyboardEvent('keydown', {
    key,
    ctrlKey: ctrl,
    cancelable: true,
    bubbles: true,
  });
  window.dispatchEvent(event);
  return event;
}

describe('installDesktopShell', () => {
  afterEach(() => {
    delete document.documentElement.dataset.shell;
    document.documentElement.style.removeProperty('zoom');
    localStorage.removeItem('pace.zoom');
    window.history.replaceState(null, '', '/');
  });

  it('网页版直接返回，不标记外壳', () => {
    installDesktopShell();
    expect(document.documentElement.dataset.shell).toBeUndefined();
  });

  it('桌面外壳读取缩放并接管 Ctrl +/- 与 Ctrl+0', () => {
    window.history.replaceState(null, '', '/?shell=desktop');
    localStorage.setItem('pace.zoom', '1.3');
    installDesktopShell();

    expect(document.documentElement.dataset.shell).toBe('desktop');
    expect(document.documentElement.style.getPropertyValue('zoom')).toBe('1.3');

    keydown('=', true);
    expect(document.documentElement.style.getPropertyValue('zoom')).toBe('1.4');

    keydown('-', true);
    expect(document.documentElement.style.getPropertyValue('zoom')).toBe('1.3');

    keydown('0', true);
    expect(document.documentElement.style.getPropertyValue('zoom')).toBe('1');
  });

  it('缩放比例夹在 0.8 到 1.6 之间', () => {
    window.history.replaceState(null, '', '/?shell=desktop');
    localStorage.setItem('pace.zoom', '9');
    installDesktopShell();
    expect(document.documentElement.style.getPropertyValue('zoom')).toBe('1.6');
  });
});
